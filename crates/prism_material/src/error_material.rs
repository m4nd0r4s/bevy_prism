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
//!
//! v0.5.1 (prism-0cz.46) extends the swap to every way a Prism material is drawn:
//!
//! | Drawn with | Quarantined as |
//! |---|---|
//! | `MeshMaterial3d<M>` | [`ErrorMaterial`] (checkerboard) |
//! | `InstancedMaterial` (`prism_instances`) | the component is taken off, so the instances stop drawing (the checkerboard needs the material's own placements) |
//! | `MeshMaterial2d<M>` (`2d`) | `ErrorMaterial2d` (checkerboard `ColorMaterial`) |
//! | `SpriteMaterial<M>` (`2d`) | the component is taken off and the sprite is tinted magenta |
//! | a `PostProcessMaterial` on a camera | the effect component is taken off the camera (the effect is disabled) |
//!
//! The way back is the same everywhere: [`RestoreQuarantined`] or [`MaterialFixed`], which the
//! per-type system of a material sends when its asset or its user module is modified.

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

/// The fix of material `name` arrived: its asset or its user module was modified. Sent by the
/// per-type systems of `add_surface_material::<M>()`; the swap systems that do not know `M`
/// (the instanced path, in `prism_instances`) listen to it together with [`RestoreQuarantined`].
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MaterialFixed(pub &'static str);

/// The owners of the quarantined errors that arrived since `seen` (the log's `total` at the last
/// call; updated).
pub fn new_quarantined_owners(log: &GpuErrorLog, seen: &mut u64) -> Vec<String> {
    if log.total == *seen {
        return Vec::new();
    }
    let new = (log.total - *seen).min(log.entries.len() as u64) as usize;
    *seen = log.total;
    log.entries[log.entries.len() - new..]
        .iter()
        .filter(|r| r.quarantined)
        .filter_map(|r| r.owner.clone())
        .collect()
}

#[cfg(feature = "2d")]
/// Did the asset `M` or the user module `user` (an asset path) get modified this frame?
fn fix_arrived<M: Asset>(
    materials: &mut MessageReader<AssetEvent<M>>,
    shaders: &mut MessageReader<AssetEvent<Shader>>,
    server: Option<&AssetServer>,
    user: &str,
) -> bool {
    let modified = materials
        .read()
        .any(|e| matches!(e, AssetEvent::Modified { .. }));
    let module_changed = shaders.read().any(|e| {
        let AssetEvent::Modified { id } = e else {
            return false;
        };
        server
            .and_then(|s| s.get_path(*id))
            .is_some_and(|p| p.path().to_string_lossy() == user)
    });
    modified || module_changed
}

/// Is `owner` the post-processing effect `name`'s pipeline label (`prism_post_<name>`)?
pub fn owns_post_label(name: &str, owner: &str) -> bool {
    owner == prism_bevy_compat::post::post_label(name)
}

/// Does a restore request (or a fix) of material `name` arrive this frame?
pub fn restore_requested(
    name: &str,
    requests: &mut MessageReader<RestoreQuarantined>,
    fixed: &mut MessageReader<MaterialFixed>,
) -> bool {
    let asked = requests
        .read()
        .any(|r| r.0.as_deref().is_none_or(|n| n == name));
    let fixed = fixed.read().any(|f| f.0 == name);
    asked || fixed
}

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
        .add_message::<MaterialFixed>()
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
    let owners = new_quarantined_owners(&log, &mut seen);
    let Some(owner) = owners.iter().find(|o| owns_label(M::NAME, o)) else {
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
    mut fixed: MessageWriter<MaterialFixed>,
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
    // The swap systems that do not know `M` (instanced path, 2D, sprites, post) follow this.
    if module_changed || !modified.is_empty() {
        fixed.write(MaterialFixed(M::NAME));
    }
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

// ---------------------------------------------------------------------------
// 2D, sprites and post-processing (prism-0cz.46)
// ---------------------------------------------------------------------------

/// The 2D error material: a `ColorMaterial` with the same magenta and black checkerboard.
#[cfg(feature = "2d")]
#[derive(Resource, Clone, Debug)]
pub struct ErrorMaterial2d(pub Handle<ColorMaterial>);

/// The original material of a quarantined `Mesh2d` entity.
#[cfg(feature = "2d")]
#[derive(Component, Clone)]
struct Quarantined2d<M: Asset>(Handle<M>);

/// The original `SpriteMaterial<M>` and tint of a quarantined sprite.
#[cfg(feature = "2d")]
#[derive(Component, Clone)]
struct QuarantinedSprite<M: Asset> {
    material: Handle<M>,
    color: Color,
}

/// Creates the [`ErrorMaterial2d`] (with Bevy's 2D plugins).
#[cfg(feature = "2d")]
pub(crate) fn create_error_material_2d(
    mut commands: Commands,
    images: Option<ResMut<Assets<Image>>>,
    materials: Option<ResMut<Assets<ColorMaterial>>>,
) {
    let (Some(mut images), Some(mut materials)) = (images, materials) else {
        return;
    };
    let tex = images.add(checker());
    commands.insert_resource(ErrorMaterial2d(materials.add(ColorMaterial {
        texture: Some(tex),
        ..default()
    })));
}

/// Systems for a `SurfaceMaterial2d` type `M` (called by `add_surface_material_2d::<M>()`).
#[cfg(feature = "2d")]
pub(crate) fn add_2d<
    M: crate::material2d::SurfaceMaterial2d + prism_bevy_compat::material2d::Material2d,
>(
    app: &mut App,
) {
    app.add_systems(Update, (quarantine_2d::<M>, restore_2d::<M>).chain());
}

/// New quarantined errors owned by `M` → `Mesh2d` entities onto the checkerboard.
#[cfg(feature = "2d")]
fn quarantine_2d<
    M: crate::material2d::SurfaceMaterial2d + prism_bevy_compat::material2d::Material2d,
>(
    log: Option<Res<GpuErrorLog>>,
    error: Option<Res<ErrorMaterial2d>>,
    entities: Query<(Entity, &MeshMaterial2d<M>)>,
    mut seen: Local<u64>,
    mut commands: Commands,
) {
    let (Some(log), Some(error)) = (log, error) else {
        return;
    };
    let owners = new_quarantined_owners(&log, &mut seen);
    let Some(owner) = owners.iter().find(|o| owns_label(M::NAME, o)) else {
        return;
    };
    let mut n = 0;
    for (e, m) in &entities {
        commands.entity(e).remove::<MeshMaterial2d<M>>().insert((
            MeshMaterial2d(error.0.clone()),
            Quarantined2d::<M>(m.0.clone()),
            MaterialQuarantine {
                owner: owner.to_string(),
                material: M::NAME,
            },
        ));
        n += 1;
    }
    if n > 0 {
        warn!(
            "prism: 2D material `{}` quarantined ({owner}); {n} entity(ies) use the error material \
             until the fix (asset or module modified)",
            M::NAME
        );
    }
}

/// The fix, or "Restore", gives the 2D material back.
#[cfg(feature = "2d")]
fn restore_2d<
    M: crate::material2d::SurfaceMaterial2d + prism_bevy_compat::material2d::Material2d,
>(
    mut requests: MessageReader<RestoreQuarantined>,
    mut materials: MessageReader<AssetEvent<M>>,
    mut shaders: MessageReader<AssetEvent<Shader>>,
    mut sent: MessageWriter<MaterialFixed>,
    server: Option<Res<AssetServer>>,
    entities: Query<(Entity, &Quarantined2d<M>)>,
    mut commands: Commands,
) {
    let user = M::info().template_spec().user_asset;
    let arrived = fix_arrived(&mut materials, &mut shaders, server.as_deref(), &user);
    if arrived {
        sent.write(MaterialFixed(M::NAME));
    }
    let asked = requests
        .read()
        .any(|r| r.0.as_deref().is_none_or(|n| n == M::NAME));
    if !(asked || arrived) || entities.is_empty() {
        return;
    }
    for (e, q) in &entities {
        commands
            .entity(e)
            .remove::<(
                Quarantined2d<M>,
                MaterialQuarantine,
                MeshMaterial2d<ColorMaterial>,
            )>()
            .insert(MeshMaterial2d(q.0.clone()));
    }
}

/// Systems for a `SpriteSurface` type `M` (called by `add_sprite_surface::<M>()`).
#[cfg(feature = "2d")]
pub(crate) fn add_sprite<M>(app: &mut App)
where
    M: crate::sprite::SpriteSurface + prism_bevy_compat::material2d::MaterialExtension2d,
    M::Data: Clone,
{
    app.add_systems(
        Update,
        (quarantine_sprite::<M>, restore_sprite::<M>).chain(),
    );
}

/// New quarantined errors owned by `M` → the sprites lose their material and turn magenta.
#[cfg(feature = "2d")]
fn quarantine_sprite<M>(
    log: Option<Res<GpuErrorLog>>,
    entities: Query<(Entity, &bevy::sprite_render::SpriteMaterial<M>, &Sprite)>,
    mut seen: Local<u64>,
    mut commands: Commands,
) where
    M: crate::sprite::SpriteSurface + prism_bevy_compat::material2d::MaterialExtension2d,
    M::Data: Clone,
{
    let Some(log) = log else {
        return;
    };
    let owners = new_quarantined_owners(&log, &mut seen);
    let Some(owner) = owners.iter().find(|o| owns_label(M::NAME, o)) else {
        return;
    };
    let mut n = 0;
    for (e, m, sprite) in &entities {
        let color = sprite.color;
        commands
            .entity(e)
            .remove::<bevy::sprite_render::SpriteMaterial<M>>()
            .insert((
                QuarantinedSprite::<M> {
                    material: m.0.clone(),
                    color,
                },
                MaterialQuarantine {
                    owner: owner.to_string(),
                    material: M::NAME,
                },
            ))
            .queue(|mut e: EntityWorldMut| {
                if let Some(mut s) = e.get_mut::<Sprite>() {
                    s.color = Color::srgb(1.0, 0.0, 1.0);
                }
            });
        n += 1;
    }
    if n > 0 {
        warn!(
            "prism: sprite material `{}` quarantined ({owner}); {n} sprite(s) draw magenta without \
             it until the fix (asset or module modified)",
            M::NAME
        );
    }
}

/// The fix, or "Restore", gives the sprite its material and tint back.
#[cfg(feature = "2d")]
fn restore_sprite<M>(
    mut requests: MessageReader<RestoreQuarantined>,
    mut materials: MessageReader<AssetEvent<M>>,
    mut shaders: MessageReader<AssetEvent<Shader>>,
    mut sent: MessageWriter<MaterialFixed>,
    server: Option<Res<AssetServer>>,
    entities: Query<(Entity, &QuarantinedSprite<M>)>,
    mut commands: Commands,
) where
    M: crate::sprite::SpriteSurface + prism_bevy_compat::material2d::MaterialExtension2d,
    M::Data: Clone,
{
    let user = M::info().template_spec().user_asset;
    let arrived = fix_arrived(&mut materials, &mut shaders, server.as_deref(), &user);
    if arrived {
        sent.write(MaterialFixed(M::NAME));
    }
    let asked = requests
        .read()
        .any(|r| r.0.as_deref().is_none_or(|n| n == M::NAME));
    if !(asked || arrived) || entities.is_empty() {
        return;
    }
    for (e, q) in &entities {
        let color = q.color;
        commands
            .entity(e)
            .remove::<(QuarantinedSprite<M>, MaterialQuarantine)>()
            .insert(bevy::sprite_render::SpriteMaterial(q.material.clone()))
            .queue(move |mut e: EntityWorldMut| {
                if let Some(mut s) = e.get_mut::<Sprite>() {
                    s.color = color;
                }
            });
    }
}

/// The effect component of a quarantined post-processing effect, taken off the camera.
#[derive(Component, Clone)]
pub struct PostQuarantined<T: Component + Clone>(pub T);

/// Systems for a post-processing type `T` (called by `add_post_process_material::<T>()`).
pub(crate) fn add_post<T: crate::post::PostProcessMaterial>(app: &mut App) {
    app.add_systems(Update, (quarantine_post::<T>, restore_post::<T>).chain());
}

/// New quarantined errors owned by the effect (`prism_post_<name>`) → the effect component is
/// taken off the cameras (the effect is disabled; the frame goes on without it).
fn quarantine_post<T: crate::post::PostProcessMaterial>(
    log: Option<Res<GpuErrorLog>>,
    entities: Query<(Entity, &T)>,
    mut seen: Local<u64>,
    mut commands: Commands,
) {
    let Some(log) = log else {
        return;
    };
    let owners = new_quarantined_owners(&log, &mut seen);
    let Some(owner) = owners.iter().find(|o| owns_post_label(T::NAME, o)) else {
        return;
    };
    let mut n = 0;
    for (e, t) in &entities {
        commands.entity(e).remove::<T>().insert((
            PostQuarantined::<T>(t.clone()),
            MaterialQuarantine {
                owner: owner.to_string(),
                material: T::NAME,
            },
        ));
        n += 1;
    }
    if n > 0 {
        warn!(
            "prism: post-processing `{}` quarantined ({owner}); disabled on {n} camera(s) until \
             the fix (module modified) or a restore",
            T::NAME
        );
    }
}

/// The fix (the user module modified) or "Restore" puts the effect back on the cameras.
fn restore_post<T: crate::post::PostProcessMaterial>(
    mut shaders: MessageReader<AssetEvent<Shader>>,
    mut requests: MessageReader<RestoreQuarantined>,
    server: Option<Res<AssetServer>>,
    entities: Query<(Entity, &PostQuarantined<T>)>,
    mut commands: Commands,
) {
    let user = T::info().template_spec().user_asset;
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
        .any(|r| r.0.as_deref().is_none_or(|n| n == T::NAME));
    if entities.is_empty() || !(asked || module_changed) {
        return;
    }
    for (e, q) in &entities {
        commands
            .entity(e)
            .remove::<(PostQuarantined<T>, MaterialQuarantine)>()
            .insert(q.0.clone());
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
