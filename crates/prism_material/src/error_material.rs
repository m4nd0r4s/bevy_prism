//! Material quarantine (prism-0cz.23, `docs/phase-5-design.md` §5.6).
//!
//! With quarantine on (`prism_gpu::GpuErrorQuarantine`, the `debug` feature or the inspector), a
//! GPU validation error whose owner is a surface material pipeline
//! (`prism_material_<name>_<pass>`, including `_instanced_<pass>`) is ignored by Prism's
//! handler, and the entities with that material (`MeshMaterial3d<M>`) start drawing with the
//! [`ErrorMaterial`] (magenta checkerboard, unlit) and get [`MaterialQuarantine`]. The swap is
//! undone automatically on the next `Modified` of the material asset or of the user's WESL module
//! (the fix), or with [`RestoreQuarantined`] (the "Restore" in the Errors panel). If the error
//! persists, the quarantine comes back on the frame in which it reappears.
//!
//! Errors without an owner by label stay "unowned" (Phase 2 policy).

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};
use prism_gpu::GpuErrorLog;

use crate::material::SurfaceMaterial;

/// The error material: magenta and black checkerboard, unlit (a `StandardMaterial`).
#[derive(Resource, Clone, Debug)]
pub struct ErrorMaterial(pub Handle<StandardMaterial>);

/// The entity is quarantined: its material (`material`) was swapped for the
/// [`ErrorMaterial`] because of a GPU error attributed to `owner` (the pipeline label).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MaterialQuarantine {
    /// Label of the erroring pipeline (`prism_material_<name>_<pass>`).
    pub owner: String,
    /// Material name (`SurfaceMaterial::NAME`).
    pub material: &'static str,
}

/// The original material of a quarantined entity.
#[derive(Component, Clone)]
struct Quarantined<M: Asset>(Handle<M>);

/// Requests restoring the quarantined materials (`Some(name)`: only those of that material).
#[derive(Message, Clone, Debug)]
pub struct RestoreQuarantined(pub Option<String>);

/// Is the label `owner` one of material `name`'s pipelines?
pub fn owns_label(name: &str, owner: &str) -> bool {
    const PASSES: &[&str] = &[
        "main",
        "prepass",
        "deferred",
        "instanced_main",
        "instanced_prepass",
        "instanced_deferred",
        "2d",
        "sprite",
    ];
    owner
        .strip_prefix("prism_material_")
        .and_then(|r| r.strip_prefix(name))
        .and_then(|r| r.strip_prefix('_'))
        .is_some_and(|pass| PASSES.contains(&pass))
}

/// 8×8 checkerboard (magenta/black), nearest sampling.
fn checker() -> Image {
    let n = 8u32;
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let on = (x + y) % 2 == 0;
            data.extend_from_slice(if on {
                &[255, 0, 255, 255]
            } else {
                &[16, 0, 16, 255]
            });
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::nearest());
    img
}

/// Creates the [`ErrorMaterial`] (with the `PbrPlugin`).
fn create_error_material(
    mut commands: Commands,
    images: Option<ResMut<Assets<Image>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(mut images), Some(mut materials)) = (images, materials) else {
        return;
    };
    let tex = images.add(checker());
    commands.insert_resource(ErrorMaterial(materials.add(StandardMaterial {
        base_color_texture: Some(tex),
        unlit: true,
        cull_mode: None,
        ..default()
    })));
}

pub(crate) fn build(app: &mut App) {
    app.add_message::<RestoreQuarantined>()
        .add_systems(PreStartup, create_error_material);
}

/// Systems for type `M` (called by `add_surface_material::<M>()`).
pub(crate) fn add<M: SurfaceMaterial + Material>(app: &mut App) {
    app.add_systems(Update, (quarantine::<M>, restore::<M>).chain());
}

/// New quarantined [`GpuErrorLog`] errors owned by `M` → entities onto the checkerboard.
fn quarantine<M: SurfaceMaterial + Material>(
    log: Option<Res<GpuErrorLog>>,
    error: Option<Res<ErrorMaterial>>,
    entities: Query<(Entity, &MeshMaterial3d<M>)>,
    mut seen: Local<u64>,
    mut commands: Commands,
) {
    let (Some(log), Some(error)) = (log, error) else {
        return;
    };
    if log.total == *seen {
        return;
    }
    let new = (log.total - *seen).min(log.entries.len() as u64) as usize;
    *seen = log.total;
    let Some(owner) = log.entries[log.entries.len() - new..]
        .iter()
        .filter(|r| r.quarantined)
        .filter_map(|r| r.owner.as_deref())
        .find(|o| owns_label(M::NAME, o))
    else {
        return;
    };
    let mut n = 0;
    for (e, m) in &entities {
        commands.entity(e).remove::<MeshMaterial3d<M>>().insert((
            MeshMaterial3d(error.0.clone()),
            Quarantined::<M>(m.0.clone()),
            MaterialQuarantine {
                owner: owner.to_string(),
                material: M::NAME,
            },
        ));
        n += 1;
    }
    if n == 0 {
        return;
    }
    warn!(
        "prism: material `{}` quarantined ({owner}); {n} entity(ies) use the error material until \
         the fix (asset or module modified)",
        M::NAME
    );
}

/// The fix (the material asset or the user module modified) or "Restore" gives the material
/// back.
fn restore<M: SurfaceMaterial + Material>(
    mut materials: MessageReader<AssetEvent<M>>,
    mut shaders: MessageReader<AssetEvent<Shader>>,
    mut requests: MessageReader<RestoreQuarantined>,
    server: Option<Res<AssetServer>>,
    entities: Query<(Entity, &Quarantined<M>)>,
    mut commands: Commands,
) {
    let modified: Vec<AssetId<M>> = materials
        .read()
        .filter_map(|e| match e {
            AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    let user = M::info().template_spec().user_asset.to_string();
    let module_changed = shaders.read().any(|e| {
        let AssetEvent::Modified { id } = e else {
            return false;
        };
        server
            .as_ref()
            .and_then(|s| s.get_path(*id))
            .is_some_and(|p| p.path().to_string_lossy() == user)
    });
    let asked = requests
        .read()
        .any(|r| r.0.as_deref().is_none_or(|n| n == M::NAME));
    if entities.is_empty() {
        return;
    }
    for (e, q) in &entities {
        if asked || module_changed || modified.contains(&q.0.id()) {
            commands
                .entity(e)
                .remove::<(
                    Quarantined<M>,
                    MaterialQuarantine,
                    MeshMaterial3d<StandardMaterial>,
                )>()
                .insert(MeshMaterial3d(q.0.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::owns_label;

    #[test]
    fn label_owner() {
        assert!(owns_label("rock", "prism_material_rock_main"));
        assert!(owns_label("rock", "prism_material_rock_instanced_prepass"));
        assert!(!owns_label("rock", "prism_material_rock_moss_main"));
        assert!(owns_label("rock_moss", "prism_material_rock_moss_main"));
        assert!(!owns_label("rock", "prism_kernel_rock"));
    }
}
