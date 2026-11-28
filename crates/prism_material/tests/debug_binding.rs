//! O binding de debug dos materiais existe só com a feature `debug` (prism-sjr.9,
//! `docs/phase-4-design.md` §4.1). Roda com e sem a feature:
//!
//!   cargo test -p prism_material --test debug_binding                    # sem: nada de debug
//!   cargo test -p prism_material --features debug --test debug_binding   # com
//!
//! Sem a feature: o layout do material (grupo 3) não tem o binding 127, o fragment composto não
//! tem o buffer de debug (reflection) e nenhum def `PRISM_DEBUG`. Com a feature e a variante
//! desligada: o layout tem o 127, mas o shader não o declara (sem custo no shader); com a
//! variante ligada, a reflection do fragment tem `@group(3) @binding(127)`.

use bevy::prelude::*;
use bevy::render::RenderApp;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/dbg.wesl")]
struct DbgMat {
    #[param]
    tint: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    normal_ts: Vec3,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    mode: u32,
}

/// `(layout do grupo 3 tem o 127, reflection do fragment tem o 127, defs têm PRISM_DEBUG)` do
/// pipeline `prism_material_dbg_mat_main`.
fn main_pipeline(gpu: &mut GpuTestContext) -> (bool, bool, bool) {
    let render = gpu.app().get_sub_app(RenderApp).unwrap().world();
    let (pipes, globals) =
        prism_bevy_compat::pipelines::details(render, "prism_material_dbg_mat_main");
    let last = pipes.last().expect("pipeline do main pass").clone();
    let layout = last.layout.iter().any(|(g, b)| *g == 3 && b.contains(&127));
    let frag = last.stages.last().unwrap().clone();
    let mut defs = frag.defs.clone();
    defs.extend(globals);
    let shaders = gpu.world().resource::<Assets<Shader>>();
    let refl = prism_shader::reflect_with(
        shaders,
        frag.shader,
        &defs,
        &prism_shader::ReflectOptions::default(),
    )
    .unwrap_or_else(|e| panic!("reflection do fragment: {e}"));
    let def = frag
        .defs
        .iter()
        .any(|d| format!("{d:?}").contains("\"PRISM_DEBUG\""));
    (layout, refl.binding_at(3, 127).is_some(), def)
}

fn render(gpu: &mut GpuTestContext) {
    gpu.render_preview_with(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            let h = world.resource_mut::<Assets<DbgMat>>().add(DbgMat {
                tint: Vec4::ONE,
                emissive: Vec4::ZERO,
                normal_ts: Vec3::Z,
                metallic: 0.0,
                roughness: 0.5,
                mode: 0,
            });
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                MeshMaterial3d(h),
                anchors.transforms[0],
            ));
        },
    );
}

#[prism_test]
fn debug_binding_only_with_feature(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    render(gpu);
    let (layout, reflected, def) = main_pipeline(gpu);
    println!(
        "feature debug = {}: layout com 127 = {layout}, reflection com 127 = {reflected}, PRISM_DEBUG = {def}",
        prism_debug::ENABLED
    );
    assert_eq!(
        layout,
        prism_debug::ENABLED,
        "binding 127 no layout só com a feature"
    );
    assert!(
        !reflected && !def,
        "variante desligada: o shader não declara o buffer"
    );
    if prism_debug::ENABLED {
        // Variante ligada (sem seleção, só `keep_variant`): o fragment declara o buffer.
        gpu.world_mut()
            .resource_mut::<prism_debug::DebugSettings>()
            .keep_variant = true;
        render(gpu);
        let (layout, reflected, def) = main_pipeline(gpu);
        assert!(
            layout && reflected && def,
            "variante ligada: {layout} {reflected} {def}"
        );
    }
}
