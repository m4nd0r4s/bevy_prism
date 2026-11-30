//! The 2D materials' debug binding exists only with the `debug` feature (prism-0cz.42, like
//! `debug_binding` for 3D). Runs with and without the feature:
//!
//!   cargo test -p prism_material --features 2d,prism_test/2d --test debug_binding2d
//!   cargo test -p prism_material --features debug,2d,prism_test/2d --test debug_binding2d
//!
//! Without the feature: the 2D material and sprite layouts (`@group(2)`) have no binding 127 and
//! the composed fragment has no `PRISM_DEBUG` def. With the feature and the variant off: the
//! layout has 127 but the shader does not declare it; with the variant on, the fragment
//! reflection has `@group(2) @binding(127)`.

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::sprite_render::SpriteMaterial;
use prism_debug::DebugSettings;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene2d, PreviewSettings2d, prism_test};

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/nan2d.wesl")]
struct Nan2d {
    #[param]
    tint: LinearRgba,
    #[param]
    glow: LinearRgba,
    #[param]
    mode: u32,
}

#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/passthrough.wesl")]
struct Passthrough;

/// `(group 2 layout has 127, fragment reflection has 127, defs have PRISM_DEBUG)` of the pipeline
/// labeled `label`.
fn pipeline(gpu: &mut GpuTestContext, label: &str) -> (bool, bool, bool) {
    let render = gpu.app().get_sub_app(RenderApp).unwrap().world();
    let (pipes, globals) = prism_bevy_compat::pipelines::details(render, label);
    let last = pipes
        .last()
        .unwrap_or_else(|| panic!("no `{label}` pipeline"))
        .clone();
    let layout = last.layout.iter().any(|(g, b)| *g == 2 && b.contains(&127));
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
    (layout, refl.binding_at(2, 127).is_some(), def)
}

fn render(gpu: &mut GpuTestContext) {
    gpu.render_preview_2d_with(
        PreviewScene2d::SpriteRow,
        &PreviewSettings2d::default(),
        |world, a| {
            let h = world.resource_mut::<Assets<Nan2d>>().add(Nan2d {
                tint: LinearRgba::WHITE,
                glow: LinearRgba::BLACK,
                mode: 0,
            });
            world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
            let p = world.resource_mut::<Assets<Passthrough>>().add(Passthrough);
            world.spawn((
                Sprite {
                    image: a.white.clone(),
                    custom_size: Some(Vec2::splat(24.0)),
                    ..default()
                },
                SpriteMaterial(p),
                a.transforms[2],
            ));
        },
    );
}

#[prism_test]
fn debug_binding_only_with_feature_2d(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_surface_material_2d::<Nan2d>()
        .add_sprite_surface::<Passthrough>();
    render(gpu);
    for label in [
        "prism_material_nan2d_2d",
        "prism_material_passthrough_sprite",
    ] {
        let (layout, shader, def) = pipeline(gpu, label);
        println!(
            "{label}, feature debug = {}: layout 127 = {layout}, shader 127 = {shader}, def = {def}",
            prism_debug::ENABLED
        );
        assert_eq!(layout, prism_debug::ENABLED, "{label}: the layout binding");
        assert!(!shader && !def, "{label}: variant off, no shader cost");
    }
    if !prism_debug::ENABLED {
        return;
    }
    // Variant on: the fragment declares the binding in the 2D material group.
    gpu.world_mut().resource_mut::<DebugSettings>().keep_variant = true;
    render(gpu);
    for label in [
        "prism_material_nan2d_2d",
        "prism_material_passthrough_sprite",
    ] {
        let (layout, shader, def) = pipeline(gpu, label);
        println!("{label}, variant on: layout 127 = {layout}, shader 127 = {shader}, def = {def}");
        assert!(layout && shader && def, "{label}");
    }
    gpu.world_mut().resource_mut::<DebugSettings>().keep_variant = false;
}
