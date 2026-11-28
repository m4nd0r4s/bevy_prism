//! Quarentena de material (prism-0cz.23, `docs/phase-5-design.md` §5.6).
//!
//! Com a quarentena ligada (`prism_gpu::GpuErrorQuarantine`, feature `debug` ou o inspector), um
//! erro de validação da GPU cujo dono é um pipeline de surface material
//! (`prism_material_<nome>_<pass>`, inclusive `_instanced_<pass>`) é ignorado pelo handler do
//! Prism, e as entidades com aquele material (`MeshMaterial3d<M>`) passam a desenhar com o
//! [`ErrorMaterial`] (xadrez magenta, sem luz) e ganham [`MaterialQuarantine`]. A troca volta
//! sozinha no próximo `Modified` do asset do material ou do módulo WESL do usuário (a correção),
//! ou com [`RestoreQuarantined`] (o "voltar" do painel Errors). Se o erro continuar, a
//! quarentena volta no frame em que ele reaparecer.
//!
//! Erros sem dono pelo label continuam "sem dono" (política da Fase 2).

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};
use prism_gpu::GpuErrorLog;

use crate::material::SurfaceMaterial;

/// O material de erro: xadrez magenta e preto, sem luz (um `StandardMaterial`).
#[derive(Resource, Clone, Debug)]
pub struct ErrorMaterial(pub Handle<StandardMaterial>);

/// A entidade está em quarentena: o material dela (`material`) foi trocado pelo
/// [`ErrorMaterial`] por um erro de GPU atribuído a `owner` (o label do pipeline).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MaterialQuarantine {
    /// Label do pipeline do erro (`prism_material_<nome>_<pass>`).
    pub owner: String,
    /// Nome do material (`SurfaceMaterial::NAME`).
    pub material: &'static str,
}

/// O material original de uma entidade em quarentena.
#[derive(Component, Clone)]
struct Quarantined<M: Asset>(Handle<M>);

/// Pede a volta dos materiais em quarentena (`Some(nome)`: só os desse material).
#[derive(Message, Clone, Debug)]
pub struct RestoreQuarantined(pub Option<String>);

/// O label `owner` é de um pipeline do material `name`?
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

/// Xadrez 8×8 (magenta/preto), amostragem nearest.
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

/// Cria o [`ErrorMaterial`] (com o `PbrPlugin`).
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

/// Sistemas do tipo `M` (chamado pelo `add_surface_material::<M>()`).
pub(crate) fn add<M: SurfaceMaterial + Material>(app: &mut App) {
    app.add_systems(Update, (quarantine::<M>, restore::<M>).chain());
}

/// Erros novos do [`GpuErrorLog`] em quarentena com dono em `M` → entidades no xadrez.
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
        "prism: material `{}` em quarentena ({owner}); {n} entidade(s) com o material de erro até \
         a correção (asset ou módulo modificado)",
        M::NAME
    );
}

/// A correção (o asset do material ou o módulo do usuário modificado) ou o "voltar" devolvem o
/// material.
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
