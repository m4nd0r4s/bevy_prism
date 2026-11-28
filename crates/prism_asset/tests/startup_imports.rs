//! prism-0cz.31 (`docs/phase-5-design.md` §5.7): os templates gerados só entram no
//! `Assets<Shader>` depois que o módulo do usuário carregou, então o `ShaderCache` do Bevy não
//! loga "unresolved import" no arranque — nem no dinâmico (`.mat.ron`, como o `material_lab`)
//! nem no tipado.
//!
//!   cargo test -p prism_asset --test startup_imports

mod common;

use bevy::asset::RecursiveDependencyLoadState;
use bevy::prelude::*;
use common::{Rock, rock_dynamic};
use prism_asset::prelude::*;
use prism_material::codegen::{TemplatePass, template_handle};
use prism_material::plugin::SurfaceHooks;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

/// Frames observados (o critério da §5.7).
const FRAMES: u32 = 60;

/// Materiais cujo fragment gerado já está no `Assets<Shader>` sem o módulo do usuário (e as
/// dependências dele) carregado: é o que faz o `ShaderCache` logar "unresolved import" quando o
/// pipeline compila antes do load (a corrida depende do tempo; a invariante, não).
fn templates_before_user_module(world: &World) -> Vec<String> {
    let Some(hooks) = world.get_resource::<SurfaceHooks>() else {
        return Vec::new();
    };
    let shaders = world.resource::<Assets<Shader>>();
    let server = world.resource::<AssetServer>();
    hooks
        .0
        .iter()
        .filter(|(spec, user)| {
            shaders.contains(template_handle(&spec.name, TemplatePass::Fragment).id())
                && !matches!(
                    server.get_recursive_dependency_load_state(user.id()),
                    Some(RecursiveDependencyLoadState::Loaded)
                )
        })
        .map(|(spec, _)| spec.name.clone())
        .collect()
}

/// Monta a cena no frame 0 com `spawn`, roda [`FRAMES`] frames (conferindo a invariante a cada
/// frame) e devolve os avisos de import.
fn unresolved_after_startup(
    gpu: &mut GpuTestContext,
    spawn: impl FnOnce(&mut World, &prism_test::PreviewAnchors),
) -> Vec<String> {
    let session = gpu.preview_begin(PreviewScene::Sphere, &PreviewSettings::default(), spawn);
    for frame in 0..FRAMES {
        let early = templates_before_user_module(gpu.world());
        assert!(
            early.is_empty(),
            "frame {frame}: templates de {early:?} antes do módulo do usuário"
        );
        gpu.update();
    }
    // A cena chegou a desenhar (os templates entraram).
    let img = gpu.preview_capture(&session);
    gpu.preview_end(session);
    assert!(img.pixel(128, 150)[..3] != img.pixel(5, 5)[..3]);
    gpu.logs_containing("unresolved import")
        .into_iter()
        .map(|l| l.message)
        .collect()
}

#[prism_test]
fn dynamic_mat_ron_has_no_unresolved_import_at_startup(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let warns = unresolved_after_startup(gpu, |world, a| {
        let mat: Handle<DynamicSurfaceMaterial> = world
            .resource::<AssetServer>()
            .load("materials/lava.mat.ron");
        world.spawn((
            Mesh3d(a.sphere.clone()),
            DynamicMaterial3d(mat),
            a.transforms[0],
        ));
    });
    assert!(warns.is_empty(), "avisos no arranque: {warns:#?}");
}

#[prism_test]
fn dynamic_in_code_has_no_unresolved_import_at_startup(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let warns = unresolved_after_startup(gpu, |world, a| {
        let mat = world
            .resource_mut::<Assets<DynamicSurfaceMaterial>>()
            .add(rock_dynamic(&Rock::default()));
        world.spawn((
            Mesh3d(a.sphere.clone()),
            DynamicMaterial3d(mat),
            a.transforms[0],
        ));
    });
    assert!(warns.is_empty(), "avisos no arranque: {warns:#?}");
}

#[prism_test]
fn typed_has_no_unresolved_import_at_startup(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let warns = unresolved_after_startup(gpu, |world, a| {
        let mat = world.resource_mut::<Assets<Rock>>().add(Rock::default());
        world.spawn((
            Mesh3d(a.sphere.clone()),
            MeshMaterial3d(mat),
            a.transforms[0],
        ));
    });
    assert!(warns.is_empty(), "avisos no arranque: {warns:#?}");
}
