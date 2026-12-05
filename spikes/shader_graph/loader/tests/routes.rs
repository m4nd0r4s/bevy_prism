//! Spike G0 (a), part 1: the format, the import path and the three ways to draw a graph.
//!
//!   cd spikes/shader_graph
//!   CARGO_INCREMENTAL=0 cargo test -p spike_pgraph_loader --features bevy/dynamic_linking --test routes -- --nocapture --test-threads=1

mod common;

use bevy::prelude::*;
use common::*;
use prism_asset::prelude::*;
use prism_test::{GpuTestContext, Tolerance};
use spike_pgraph_loader::graph;

const STONE: &str = include_str!("../assets/materials/stone.pgraph");

/// The proposal's own sample (section 2.5) reads with serde + ron 0.12.3.
#[test]
fn proposal_sample_parses() {
    let text = include_str!("../assets/materials/moss_stone.pgraph");
    let g = graph::parse(text).unwrap_or_else(|e| panic!("{e}"));
    println!(
        "moss_stone.pgraph: {} nodes, {} properties, {} groups, {} comments",
        g.nodes.len(),
        g.properties.len(),
        g.groups.len(),
        g.comments.len()
    );
    assert_eq!(g.nodes.len(), 27);
    assert_eq!(g.properties.len(), 6);
    // `From("tint", "rgb")` and `From("rgb")` share a variant; `Const((0.0, 1.0, 0.0))` is a vector.
    let breakup = g.nodes.iter().find(|n| n.id == "breakup").unwrap();
    // Finding: serde's `deserialize_any` hands ron's `I32(4)` over as an anonymous tuple, so the
    // name is lost and `I32(4)` reads like `(4)`. G1 reads literals with `prism_asset::value::Lit`
    // (`Call("I32", [4])`) from `RawValue`s, as `.mat.ron` does, not with a derived `Lit`.
    assert_eq!(
        breakup.inputs.0[1].1,
        graph::Wire::Const(graph::Lit::Vec(vec![4.0]))
    );
    let up = g.nodes.iter().find(|n| n.id == "up").unwrap();
    assert_eq!(
        up.inputs.0[1].1,
        graph::Wire::Const(graph::Lit::Vec(vec![0.0, 1.0, 0.0]))
    );
    let base = g.nodes.iter().find(|n| n.id == "base").unwrap();
    assert_eq!(
        base.inputs.0[1].1,
        graph::Wire::From("tint".into(), Some("rgb".into()))
    );
}

#[test]
fn compiles_to_the_expected_text() {
    let g = graph::parse(STONE).unwrap();
    let c = graph::compile(&g, "materials/stone.pgraph").unwrap();
    println!("{}", c.wesl);
    assert_eq!(
        c.wesl,
        "// Generated from materials/stone.pgraph (surface@1). Edit the graph, not this file.\n\
         import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
         import prism_generated::stone;\n\
         \n\
         fn surface(in: SurfaceInput) -> Surface {\n    \
             var s = default_surface();\n    \
             let col = stone::params.tint.rgb * stone::params.gain;\n    \
             s.base_color = col;\n    \
             s.roughness = 0.6;\n    \
             return s;\n}\n"
    );
}

/// Without the one-line change in `prism_material::codegen::user_module_path`, the module of a
/// `.pgraph` keeps its extension and is not a WESL path.
#[test]
fn user_module_path_knows_pgraph() {
    let p = prism_material::codegen::user_module_path("materials/stone.pgraph");
    println!("user_module_path(\"materials/stone.pgraph\") = {p}");
    assert_eq!(p, "package::materials::stone");
}

fn stone_values() -> (LinearRgba, f32) {
    (TINT, 1.3)
}

fn register(app: &mut App) {
    app.add_surface_material_asset::<Stone>()
        .add_surface_material_asset::<StoneRef>();
}

/// Route 1: `#[material(shader = "materials/stone.pgraph")]` on a Rust type draws exactly what the
/// hand-written twin draws.
#[test]
fn typed_host_equals_handwritten() {
    let Some((mut gpu, _fs)) = hot("typed_host", |_| {}, register) else {
        return;
    };
    let (tint, gain) = stone_values();
    let g = gpu
        .world_mut()
        .resource_mut::<Assets<Stone>>()
        .add(Stone { tint, gain });
    let r = gpu
        .world_mut()
        .resource_mut::<Assets<StoneRef>>()
        .add(StoneRef { tint, gain });
    let (s1, graph_img) = sphere(&mut gpu, &g);
    gpu.preview_end(s1);
    let (s2, ref_img) = sphere(&mut gpu, &r);
    gpu.preview_end(s2);
    gpu.assert_images_match(
        "typed_host_vs_handwritten",
        &graph_img,
        &ref_img,
        Tolerance::Exact,
    );
    // Control: a different gain does draw differently.
    let other = gpu
        .world_mut()
        .resource_mut::<Assets<StoneRef>>()
        .add(StoneRef { tint, gain: 0.4 });
    let (s3, ctl) = sphere(&mut gpu, &other);
    gpu.preview_end(s3);
    gpu.assert_images_differ("typed_host_control", &graph_img, &ctl);
    let seen = gpu
        .world()
        .resource::<spike_pgraph_loader::PgraphRegistry>()
        .clone();
    let seen = seen
        .seen("materials/stone.pgraph")
        .expect("loaded by the Shader loader");
    println!(
        "shader loads: {}, material loads: {}",
        seen.shader_loads, seen.material_loads
    );
    assert_eq!(seen.shader_loads, 1);
    assert_eq!(seen.material_loads, 0);
    let img = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/pgraph_typed.png");
    let _ = graph_img.save_png(&img);
}

/// Route 2: the graph owns the layout. `load::<DynamicSurfaceMaterial>("x.pgraph")`.
#[test]
fn graph_owned_layout_equals_handwritten() {
    let Some((mut gpu, _fs)) = hot("graph_owned", |_| {}, register) else {
        return;
    };
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/stone_dyn.pgraph");
    {
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        let mut m = a.get_mut(&h).unwrap();
        m.set("gain", 1.3f32).unwrap();
        println!("defaults from the graph: tint = {:?}", m.get("tint"));
    }
    let r = gpu
        .world_mut()
        .resource_mut::<Assets<StoneRef>>()
        .add(StoneRef {
            tint: TINT,
            gain: 1.3,
        });
    let (s1, dyn_img) = dyn_sphere(&mut gpu, &h);
    gpu.preview_end(s1);
    let (s2, ref_img) = sphere(&mut gpu, &r);
    gpu.preview_end(s2);
    gpu.assert_images_match(
        "graph_owned_vs_handwritten",
        &dyn_img,
        &ref_img,
        Tolerance::Exact,
    );
    let _ = dyn_img.save_png(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/pgraph_dynamic.png"),
    );
}

/// Route 3: a `.mat.ron` with `shader:` pointing at the graph (the layout from the RON).
#[test]
fn matron_with_graph_shader_equals_handwritten() {
    let Some((mut gpu, _fs)) = hot("matron", |_| {}, register) else {
        return;
    };
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/stone_dyn_m.mat.ron");
    {
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&h).unwrap().set("gain", 1.3f32).unwrap();
    }
    let r = gpu
        .world_mut()
        .resource_mut::<Assets<StoneRef>>()
        .add(StoneRef {
            tint: TINT,
            gain: 1.3,
        });
    let (s1, dyn_img) = dyn_sphere(&mut gpu, &h);
    gpu.preview_end(s1);
    let (s2, ref_img) = sphere(&mut gpu, &r);
    gpu.preview_end(s2);
    gpu.assert_images_match(
        "matron_graph_vs_handwritten",
        &dyn_img,
        &ref_img,
        Tolerance::Exact,
    );
}

#[allow(dead_code)]
fn _unused(_: &GpuTestContext) {}

/// Two loaders produce a `DynamicSurfaceMaterial` (the `.mat.ron` one has no extension, the graph
/// one has `pgraph`). Bevy resolves it by asset type first and by extension second, and when
/// the extension settles nothing (`mat.ron` is nobody's extension for that type) it takes the
/// **last registered** with a warning. So the order of the two plugins decides whether
/// `.mat.ron` files still load.
#[test]
fn loader_registration_order_matters() {
    use prism_asset::DynamicSurfaceMaterialPlugin;
    use prism_test::GpuTestConfig;
    use spike_pgraph_loader::PgraphPlugin;
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    // The graph plugin LAST: its material loader is the last for the type.
    gpu.app()
        .add_plugins((DynamicSurfaceMaterialPlugin, PgraphPlugin));
    let h: Handle<DynamicSurfaceMaterial> = gpu
        .world()
        .resource::<AssetServer>()
        .load("materials/stone_dyn_m.mat.ron");
    let id = h.id().untyped();
    for _ in 0..200 {
        gpu.update();
        if gpu
            .world()
            .resource::<AssetServer>()
            .is_loaded_with_dependencies(id)
        {
            break;
        }
    }
    let state = gpu.world().resource::<AssetServer>().load_state(id);
    println!("  graph plugin last: the .mat.ron loads as {state:?}");
    assert!(
        matches!(state, bevy::asset::LoadState::Failed(_)),
        "the graph loader took the .mat.ron: {state:?}"
    );
}
