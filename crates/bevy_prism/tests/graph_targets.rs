//! The post and particle targets on the GPU (proposal §3.4, session G8), against the real
//! pipelines (so naga validates the generated text against the real contracts):
//!
//! - `graph_vignette_equals_the_user_vignette`: a `PostProcessMaterial` whose `post()` is a graph
//!   draws the same pixels as the hand-written vignette (`Tolerance::Exact`);
//! - `graph_embers_are_the_hand_written_embers`: a `ParticleModule` whose `spawn()` and `update()`
//!   are a graph gives the **same particles, bit for bit**, as its WESL twin (same seed, same
//!   steps; the counters and the attribute ranges follow);
//! - `an_attribute_the_layout_lacks_is_mapped_to_the_node`: the text that gets through to the
//!   gate with an attribute the Rust type lacks fails there, and the error names the node and the
//!   port.
//!
//!   cargo test -p bevy_prism --test graph_targets

use bevy::prelude::*;
use bevy_prism::asset::{GraphDiagnostics, PgraphPlugin};
use bevy_prism::particles::Spawn;
use bevy_prism::prelude::*;
use prism_test::{
    GpuTestContext, ParticleSim, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
    row_materials,
};

// The examples format with their own (compact) rustfmt.toml: not this file's business.
#[rustfmt::skip]
#[path = "../examples/support/graph_targets.rs"]
mod graph_targets;
use graph_targets::{EmbersRef, GraphEmbers, Vignette, VignetteGraph};

fn spheres(gpu: &mut GpuTestContext, s: &PreviewSettings) -> Rgba8Image {
    gpu.render_preview_with(PreviewScene::SpheresRow, s, |world, anchors| {
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(AlphaMode::Opaque, 1.0, None))
        {
            let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
            world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
        }
    })
}

#[prism_test]
fn graph_vignette_equals_the_user_vignette(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_plugins(PgraphPlugin::default())
        .add_post_process_material::<Vignette>()
        .add_post_process_material::<VignetteGraph>();
    let by_hand = spheres(gpu, &PreviewSettings::default().post(Vignette::new()));
    let graph = spheres(gpu, &PreviewSettings::default().post(VignetteGraph::new()));
    gpu.assert_images_match(
        "graph_vignette_equals_the_user_vignette",
        &by_hand,
        &graph,
        Tolerance::Exact,
    );
    // The controls: the effect is there, and the graph's params are live.
    let plain = spheres(gpu, &PreviewSettings::default());
    gpu.assert_images_differ("graph_vignette_control_plain", &graph, &plain);
    let mut weaker = VignetteGraph::new();
    weaker.intensity = 0.2;
    let weak = spheres(gpu, &PreviewSettings::default().post(weaker));
    gpu.assert_images_differ("graph_vignette_control_param", &graph, &weak);
    // No graph diagnostic is an error (the host check ran against the registered effect).
    assert!(gpu.world().resource::<GraphDiagnostics>().is_clean());
    // The registered effect is a host with its fields (what the check and the palette read).
    let hosts = gpu.world().resource::<bevy_prism::asset::GraphHosts>();
    let h = hosts
        .find(prism_nodes::HostKind::Post, "vignette_graph")
        .expect("the effect is mirrored into GraphHosts");
    let names: Vec<&str> = h.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["color", "intensity", "radius", "smoothness"]);
    assert!(h.reads.is_empty());
}

/// The module's particles after 1 s of a burst, in a canonical order.
fn embers<M: ParticleModule + 'static>(module: M, graph: bool) -> Option<(Vec<M::Layout>, u32)> {
    let mut gpu = GpuTestContext::new()?;
    if graph {
        // The block library (`bevy_prism::particles::*`) is registered by the particles plugin:
        // the graph's nodes call it, so it goes first.
        gpu.app()
            .add_plugins(bevy_prism::particles::PrismParticlesPlugin);
        gpu.app().add_plugins(PgraphPlugin::default());
    }
    let mut sim = ParticleSim::new(&mut gpu, module)
        .seed(42)
        .spawn(Spawn::burst(600))
        .max_lifetime(3.0);
    sim.run_seconds(1.0);
    let ps = sim.read_canonical();
    let alive = sim.stats().alive;
    Some((ps, alive))
}

#[test]
fn graph_embers_are_the_hand_written_embers() {
    let Some((by_hand, hand_alive)) = embers(EmbersRef::new(), false) else {
        println!("SKIP graph_embers_are_the_hand_written_embers (no GPU adapter)");
        return;
    };
    let (graph, graph_alive) = embers(GraphEmbers::new(), true).expect("a GPU");
    // The counters.
    assert_eq!(
        by_hand.len(),
        600,
        "every spawn of the burst is alive after 1 s"
    );
    assert_eq!((graph.len(), graph_alive), (by_hand.len(), hand_alive));
    // The particles: the same set, bit for bit (the same blocks, salts and operations).
    assert_eq!(
        graph, by_hand,
        "the graph's particles are the hand-written module's"
    );
    // The ranges the constants say: a life of 2.4 s x [0.8, 1.2), a start on the 0.45 m disc.
    let (lo, hi) = graph.iter().fold((f32::MAX, f32::MIN), |(a, b), p| {
        (a.min(p.life), b.max(p.life))
    });
    assert!(
        lo >= 2.4 * 0.8 - 1e-3 && hi <= 2.4 * 1.2 + 1e-3,
        "life in [{lo}, {hi}]"
    );
    assert!(
        graph
            .iter()
            .all(|p| p.age > 0.9 && p.age < 1.1 && p.size > 0.0 && p.size <= 0.12 * 1.02)
    );
}

#[derive(Resource, Default)]
struct Seen(Vec<String>);

/// A particle module (standard layout) whose graph (`assets/vfx/graph_embers_bad.pgraph`, a
/// fixture) writes `heat`, an attribute the standard layout lacks.
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/graph_embers_bad.pgraph", capacity = 64)]
struct GraphEmbersBad {
    #[param]
    gain: f32,
}

#[test]
fn an_attribute_the_layout_lacks_is_mapped_to_the_node() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP an_attribute_the_layout_lacks_is_mapped_to_the_node (no GPU adapter)");
        return;
    };
    // No host check runs here (this app has no mirror of the particle registry in `GraphHosts`),
    // so the text reaches the gate, the way a graph written for another layout would.
    gpu.app()
        .add_plugins(bevy_prism::particles::PrismParticlesPlugin);
    gpu.app().add_plugins(PgraphPlugin::default());
    gpu.app().init_resource::<Seen>().add_systems(
        Last,
        |mut ev: MessageReader<ShaderError>, mut seen: ResMut<Seen>| {
            seen.0.extend(ev.read().map(|e| format!("{:?}", e.0)));
        },
    );
    let mut sim = ParticleSim::new(&mut gpu, GraphEmbersBad { gain: 1.0 })
        .seed(1)
        .spawn(Spawn::burst(8));
    sim.gpu().set_frame_budget(400);
    // The module never compiles: the step gives up after its frame budget.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sim.steps(1);
    }));
    for _ in 0..300 {
        gpu.app().update();
    }
    let _ = &gpu.world().resource::<Seen>().0;
    let d = gpu.world().resource::<GraphDiagnostics>();
    let all = d.of("vfx/graph_embers_bad.pgraph");
    let hit = all
        .iter()
        .find(|g| g.node.as_deref() == Some("spawn") && g.port.as_deref() == Some("heat"));
    assert!(
        hit.is_some(),
        "the error names the node and the port: {all:#?}"
    );
}
