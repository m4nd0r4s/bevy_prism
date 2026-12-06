//! The acceptance demo of the shader graph (proposal §4.5, prism-c9z.8): `rock_graph.pgraph`, 71 nodes,
//! draws what `rock.wesl` draws, three ways:
//!
//! **Measured on Metal (Apple M4 Pro): `Tolerance::Exact` is not reached for the graph.** The code
//! rock drawn twice is bit for bit the same, and the three graph routes are the same picture as
//! each other, but they differ from `rock.wesl` by one level of 255 on about 0.04 % of the pixels
//! (the program has another shape: `let`s and blocks the compiler fused instead of `var`s and
//! `*=`; Metal's fast math contracts it differently). The recorded fallback of the proposal (§9.1,
//! question 7) is held instead: `MaxDiff { max: 1, mean: 0.01 }`, and the numbers are printed.
//!
//! - **(A)** a typed `RockHost` with the fields of `Rock` and `shader = "materials/rock_host.pgraph"`
//!   (the graph as WESL, the Rust type owns the layout);
//! - **(B)** the dynamic material the graph defines (`materials/rock_graph.pgraph`, the graph owns the
//!   layout, `Instance("wetness")` included);
//! - **(C)** the graph's "Convert to code" (`materials/rock_exported.wesl`) in place of `rock.wesl`.
//!
//! One scene (a ground tile and three rocks: with moss, bare, small; the ground uses the mesh UV
//! and no normal map, so every `@if` of `rock.wesl` is on screen), drawn by the entities of each
//! family in turn under three rain fronts (dry, half wet, soaked). The controls differ.
//!
//!   cargo test -p bevy_prism --test graph_rock -- --nocapture

use bevy::ecs::world::CommandQueue;
use bevy::prelude::*;
use bevy_prism::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSession, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
};

// The examples format with their own (compact) rustfmt.toml: not this file's business.
#[rustfmt::skip]
#[path = "../examples/support/graph_rock.rs"]
mod graph_rock;
use graph_rock::*;

/// Dry, a front half way, soaked: the x of the rain front in the group's frame.
const FRONTS: [f32; 3] = [-9.0, 0.3, 1.5];

struct Scene {
    session: PreviewSession,
    entities: Vec<(Entity, usize, f32)>,
    looks: Looks,
}

fn scene(gpu: &mut GpuTestContext) -> Scene {
    gpu.app().add_plugins(PrismMaterialPlugin);
    add_materials(gpu.app());
    gpu.app().add_systems(Update, sync_wet);
    let textures = cpu_textures(&mut gpu.world_mut().resource_mut::<Assets<Image>>());
    let mut looks = {
        let w = gpu.world_mut();
        let mut rocks = w.remove_resource::<Assets<Rock>>().unwrap();
        let mut graphs = w.remove_resource::<Assets<RockHost>>().unwrap();
        let mut exported = w.remove_resource::<Assets<RockExported>>().unwrap();
        let l = make_looks(&mut rocks, &mut graphs, &mut exported, &textures);
        w.insert_resource(rocks);
        w.insert_resource(graphs);
        w.insert_resource(exported);
        l
    };
    // The dynamic graph: load it, then one copy per look.
    let base: Handle<DynamicSurfaceMaterial> = gpu
        .world()
        .resource::<AssetServer>()
        .load(DYNAMIC.to_string());
    let id = base.id().untyped();
    gpu.update_until("loading rock_graph.pgraph as a material", 900, |w| {
        let s = w.resource::<AssetServer>();
        if let bevy::asset::LoadState::Failed(e) = s.load_state(id) {
            panic!("{DYNAMIC}: {e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    looks.dynamic = {
        let mut mats = gpu
            .world_mut()
            .remove_resource::<Assets<DynamicSurfaceMaterial>>()
            .unwrap();
        let d = derive_dynamic(&base, &mut mats, &textures);
        gpu.world_mut().insert_resource(mats);
        d
    };
    let meshes = make_meshes(&mut gpu.world_mut().resource_mut::<Assets<Mesh>>());
    let mut entities = Vec::new();
    let l = looks.clone();
    let settings = PreviewSettings {
        size: UVec2::new(640, 480),
        frames: 6,
        ..PreviewSettings::default()
    };
    let session = gpu.preview_begin(PreviewScene::Floor, &settings, |world, _| {
        let mut queue = CommandQueue::default();
        let mut commands = Commands::new(&mut queue, world);
        entities = spawn_group(
            &mut commands,
            Vec3::new(0.0, 0.35, 0.0),
            Family::Code,
            &meshes,
            &l,
        );
        queue.apply(world);
    });
    Scene {
        session,
        entities,
        looks,
    }
}

fn apply(
    gpu: &mut GpuTestContext,
    s: &Scene,
    family: Family,
    front: f32,
    look_of: fn(usize) -> usize,
) {
    let world = gpu.world_mut();
    let mut queue = CommandQueue::default();
    {
        let mut commands = Commands::new(&mut queue, world);
        for &(e, look, x) in &s.entities {
            let wet = if look == 2 {
                0.15
            } else {
                wetness_at(x, front)
            };
            assign(&mut commands, e, look_of(look), wet, family, &s.looks);
            // `Wet` is the source of truth: `sync_wet` copies it into the instance component on the
            // next frame. (An entity that changes the type of its material and of its instance
            // component in one flush draws with stale instance data until the component is
            // written again: prism-3xc.26.)
            commands.entity(e).insert(Wet(wet));
        }
    }
    queue.apply(world);
}

fn draw(gpu: &mut GpuTestContext, s: &Scene, family: Family, front: f32) -> Rgba8Image {
    apply(gpu, s, family, front, |l| l);
    // A new family compiles its pipelines over a few frames; then every `Wet` is written once
    // more, which `sync_wet` copies into the instance component. (An entity that changes the type
    // of its material and of its instance component in one flush draws with stale instance data
    // until the component is written again: prism-3xc.26.)
    gpu.update_n(8);
    for &(e, _, _) in &s.entities {
        if let Some(mut w) = gpu.world_mut().entity_mut(e).get_mut::<Wet>() {
            w.set_changed();
        }
    }
    gpu.update_n(8);
    gpu.preview_capture(&s.session)
}

/// The tolerance the graph is held to (proposal §9.1, question 7): `Tolerance::Exact` is not
/// reachable on Metal for a program of a different shape (see the module docs), and the recorded
/// fallback is one level of 255 on a few pixels.
const FALLBACK: Tolerance = Tolerance::MaxDiff { max: 1, mean: 0.01 };

#[prism_test]
fn the_rock_graph_is_the_rock_written_by_hand(gpu: &mut GpuTestContext) {
    let s = scene(gpu);
    let mut reference = Vec::new();
    for front in FRONTS {
        reference.push(draw(gpu, &s, Family::Code, front));
    }
    if let Some(dir) = std::env::var_os("PRISM_ROCK_DIR") {
        for (i, img) in reference.iter().enumerate() {
            let _ = img.save_png(&std::path::Path::new(&dir).join(format!("code_{i}.png")));
        }
    }
    // The harness is exact: the same program drawn again is the same picture, bit for bit.
    let again = draw(gpu, &s, Family::Code, FRONTS[1]);
    gpu.assert_images_match("rock_code_twice", &reference[1], &again, Tolerance::Exact);
    // The reference itself is a rock: the rain changes it (the instance value reaches the draw).
    gpu.assert_images_differ("rock_dry_vs_soaked", &reference[0], &reference[2]);
    for family in [Family::Graph, Family::Dynamic, Family::Exported] {
        for (i, front) in FRONTS.into_iter().enumerate() {
            let img = draw(gpu, &s, family, front);
            let d = prism_test::ImageDiff::compute(&reference[i], &img);
            println!(
                "ROCK {}: front {front:+.1}: max {}/255, mean {:.5}, {} of {} pixels differ (Exact: {})",
                family.name(),
                d.max,
                d.mean,
                d.over(0),
                d.total,
                if d.over(0) == 0 { "yes" } else { "no" }
            );
            let name = format!("rock_{family:?}_front_{i}").to_lowercase();
            gpu.assert_images_match(&name, &reference[i], &img, FALLBACK);
        }
    }
    // A control the comparison can fail on: the bare rock's material on the mossy rocks.
    apply(gpu, &s, Family::Graph, FRONTS[1], |l| {
        if l == 0 { 1 } else { l }
    });
    let bare = gpu.preview_capture(&s.session);
    gpu.assert_images_differ("rock_control_bare_moss", &reference[1], &bare);
    gpu.preview_end(s.session);
}
