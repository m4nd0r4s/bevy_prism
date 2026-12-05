//! The canary of the shader graph (proposal §4.5, "the honest risk"; prism-c9z.1): the graph
//! `moss_stone.pgraph` draws **exactly** (`Tolerance::Exact`) what its hand-written twin
//! `moss_stone_ref.wesl` draws, on the three routes of §2.9. The twin is written in the style of
//! `rock.wesl` (`var`, `*=`, its own order of statements): the graph's text differs from it, the
//! expression tree does not, and the question is whether naga and Metal agree.
//!
//!   cargo test -p prism_asset --features graph --test graph_canary -- --nocapture

mod graph_common;

use bevy::prelude::*;
use graph_common::*;
use prism_asset::prelude::*;
use prism_test::{GpuTestContext, Rgba8Image, Tolerance, prism_test};

const TWIN: &str = "materials/moss_stone_ref.mat.ron";
const GRAPH_MAT: &str = "materials/moss_stone_mat.mat.ron";
const PGRAPH: &str = "materials/moss_stone.pgraph";
const WET: &str = "materials/moss_stone_wet.mat.ron";

fn setup(gpu: &mut GpuTestContext) {
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
}

fn draw(gpu: &mut GpuTestContext, h: &Handle<DynamicSurfaceMaterial>) -> Rgba8Image {
    let (s, img) = dyn_sphere(gpu, h);
    gpu.preview_end(s);
    img
}

fn set(
    gpu: &mut GpuTestContext,
    h: &Handle<DynamicSurfaceMaterial>,
    f: impl FnOnce(&mut DynamicSurfaceMaterial),
) {
    let mut a = gpu
        .world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>();
    f(&mut a.get_mut(h).expect("loaded"));
}

/// The numbers of one comparison, printed so a run records them.
fn record(label: &str, a: &Rgba8Image, b: &Rgba8Image) {
    let d = prism_test::ImageDiff::compute(a, b);
    println!(
        "CANARY {label}: max {}/255, mean {:.4}, {} of {} pixels differ",
        d.max,
        d.mean,
        d.over(0),
        d.total
    );
}

/// A `.mat.ron` with `graph:` against the twin, with the variant on and off.
#[prism_test]
fn graph_instance_equals_the_hand_written_twin(gpu: &mut GpuTestContext) {
    setup(gpu);
    let twin = load::<DynamicSurfaceMaterial>(gpu, TWIN);
    let graph = load::<DynamicSurfaceMaterial>(gpu, GRAPH_MAT);
    for triplanar in [true, false] {
        for h in [&twin, &graph] {
            set(gpu, h, |m| {
                m.set_variant("triplanar", triplanar).unwrap();
            });
        }
        let a = draw(gpu, &twin);
        let b = draw(gpu, &graph);
        record(&format!("triplanar={triplanar}"), &a, &b);
        gpu.assert_images_match(
            &format!("canary_graph_vs_twin_triplanar_{triplanar}"),
            &a,
            &b,
            Tolerance::Exact,
        );
        if triplanar {
            gpu.assert_golden("graph_moss_stone", &b, Tolerance::Exact);
        }
    }
    // The control: another value does draw differently, so the comparison can fail.
    set(gpu, &graph, |m| {
        m.set("tint", LinearRgba::new(0.2, 0.2, 0.9, 1.0)).unwrap();
    });
    let a = draw(gpu, &twin);
    let c = draw(gpu, &graph);
    gpu.assert_images_differ("canary_control", &a, &c);
}

/// The `.pgraph` itself as the material (no texture assigned: the fallback image).
#[prism_test]
fn pgraph_as_a_material_equals_the_twin(gpu: &mut GpuTestContext) {
    setup(gpu);
    let twin = load::<DynamicSurfaceMaterial>(gpu, TWIN);
    let direct = load::<DynamicSurfaceMaterial>(gpu, PGRAPH);
    // The `.pgraph` has no texture of its own: take the twin's away too.
    set(gpu, &twin, |m| {
        m.set_texture("albedo", None).unwrap();
    });
    let a = draw(gpu, &twin);
    let b = draw(gpu, &direct);
    record("pgraph as a material, no texture", &a, &b);
    gpu.assert_images_match("canary_pgraph_direct", &a, &b, Tolerance::Exact);
}

/// A child `.mat.ron` of a `graph:` instance that overrides values, against the twin with the same
/// values.
#[prism_test]
fn a_child_of_a_graph_instance_equals_the_twin(gpu: &mut GpuTestContext) {
    setup(gpu);
    let twin = load::<DynamicSurfaceMaterial>(gpu, TWIN);
    let wet = load::<DynamicSurfaceMaterial>(gpu, WET);
    // moss_amount 0.95, scale 0.8, triplanar off (and the texture of its parent).
    set(gpu, &twin, |m| {
        m.set("moss_amount", 0.95f32).unwrap();
        m.set("scale", 0.8f32).unwrap();
        m.set_variant("triplanar", false).unwrap();
    });
    let a = draw(gpu, &twin);
    let b = draw(gpu, &wet);
    record("child with overrides", &a, &b);
    gpu.assert_images_match("canary_child", &a, &b, Tolerance::Exact);
}

/// A graph as a typed material's shader (`host`): the twin's fields on a Rust type.
#[derive(prism_material::prelude::SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/moss_stone_host.pgraph")]
struct MossHost {
    #[param]
    tint: LinearRgba,
    #[param]
    moss_tint: LinearRgba,
    #[param]
    scale: f32,
    #[param]
    moss_amount: f32,
    #[texture]
    albedo: Option<Handle<Image>>,
    #[variant]
    triplanar: bool,
}

#[prism_test]
fn a_graph_as_a_typed_materials_shader_equals_the_twin(gpu: &mut GpuTestContext) {
    // The host graph is the sample with `host: "moss_host"` (the Rust type's name).
    gpu.app().add_surface_material_asset::<MossHost>();
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    let twin = load::<DynamicSurfaceMaterial>(gpu, TWIN);
    let img = gpu
        .world()
        .resource::<AssetServer>()
        .load::<Image>("textures/moss.png");
    let host = gpu
        .world_mut()
        .resource_mut::<Assets<MossHost>>()
        .add(MossHost {
            tint: LinearRgba::new(0.62, 0.58, 0.52, 1.0),
            moss_tint: LinearRgba::new(0.18, 0.32, 0.08, 1.0),
            scale: 0.5,
            moss_amount: 0.6,
            albedo: Some(img),
            triplanar: true,
        });
    // Wait for the texture.
    gpu.update_n(30);
    let a = draw(gpu, &twin);
    let (s, b) = sphere(gpu, &host);
    gpu.preview_end(s);
    record("typed host", &a, &b);
    gpu.assert_images_match("canary_typed_host", &a, &b, Tolerance::Exact);
}
