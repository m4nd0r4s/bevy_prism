//! The materials' debug binding exists only with the `debug` feature (prism-sjr.9,
//! `docs/phase-4-design.md` §4.1). Runs with and without the feature:
//!
//!   cargo test -p prism_material --test debug_binding                    # without: no debug at all
//!   cargo test -p prism_material --features debug --test debug_binding   # with
//!
//! Without the feature: the material layout (group 3) has no binding 127, the composed fragment
//! has no debug buffer (reflection) and no `PRISM_DEBUG` def. With the feature and the variant
//! off: the layout has 127, but the shader does not declare it (no shader cost); with the
//! variant on, the fragment reflection has `@group(3) @binding(127)`.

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

/// `(group 3 layout has 127, fragment reflection has 127, defs have PRISM_DEBUG)` of the
/// `prism_material_dbg_mat_main` pipeline.
fn main_pipeline(gpu: &mut GpuTestContext) -> (bool, bool, bool) {
    let render = gpu.app().get_sub_app(RenderApp).unwrap().world();
    let (pipes, globals) =
        prism_bevy_compat::pipelines::details(render, "prism_material_dbg_mat_main");
    let last = pipes.last().expect("main pass pipeline").clone();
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
    .unwrap_or_else(|e| panic!("fragment reflection: {e}"));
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
        "feature debug = {}: layout with 127 = {layout}, reflection with 127 = {reflected}, PRISM_DEBUG = {def}",
        prism_debug::ENABLED
    );
    assert_eq!(
        layout,
        prism_debug::ENABLED,
        "binding 127 in the layout only with the feature"
    );
    assert!(
        !reflected && !def,
        "variant off: the shader does not declare the buffer"
    );
    if prism_debug::ENABLED {
        // Variant on (no selection, only `keep_variant`): the fragment declares the buffer.
        gpu.world_mut()
            .resource_mut::<prism_debug::DebugSettings>()
            .keep_variant = true;
        render(gpu);
        let (layout, reflected, def) = main_pipeline(gpu);
        assert!(
            layout && reflected && def,
            "variant on: {layout} {reflected} {def}"
        );
    }
}
