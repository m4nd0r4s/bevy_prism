//! Hot reload harness (prism-sjr.19, `docs/phase-4-design.md` §6.1-6.2): a `.mat.ron` modified
//! through the in-memory source arrives as `AssetEvent::Modified`, the parent reloads the child
//! (loader dependency, B6) and the pipeline counter counts by label prefix.
//!
//!   cargo test -p prism_asset --test hot_smoke

mod common;

use bevy::asset::LoadState;
use bevy::prelude::*;
use common::Rock;
use prism_bevy_compat::pipelines;
use prism_bevy_compat::schedule::RenderApp;
use prism_test::{GpuTestConfig, GpuTestContext, PreviewScene, PreviewSettings};

#[derive(Resource, Default)]
struct Events(Vec<AssetEvent<Rock>>);

fn collect(mut ev: MessageReader<AssetEvent<Rock>>, mut out: ResMut<Events>) {
    out.0.extend(ev.read().cloned());
}

fn load(gpu: &mut GpuTestContext, path: &str) -> Handle<Rock> {
    let h: Handle<Rock> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id();
    gpu.update_until(path, 600, |w| {
        let s = w.resource::<AssetServer>();
        if let LoadState::Failed(e) = s.load_state(id) {
            panic!("{e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    h
}

fn modified(gpu: &GpuTestContext, h: &Handle<Rock>) -> bool {
    gpu.world()
        .resource::<Events>()
        .0
        .iter()
        .any(|e| *e == AssetEvent::Modified { id: h.id() })
}

#[test]
fn hot_smoke() {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP hot_smoke (no GPU adapter)");
        return;
    };
    common::setup(gpu.app());
    gpu.app()
        .init_resource::<Events>()
        .add_systems(PostUpdate, collect.after(bevy::asset::AssetEventSystems));
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    // The files in `assets/` were copied into memory.
    let rock_src = fs
        .read("materials/rock.mat.ron")
        .expect("copied from assets/");
    let rock = load(&mut gpu, "materials/rock.mat.ron");
    let mossy = load(&mut gpu, "materials/rock_mossy.mat.ron");
    gpu.world_mut().resource_mut::<Events>().0.clear();

    // (1) The file itself modified → `Modified` and the new value.
    fs.modify(
        "materials/rock_mossy.mat.ron",
        "( parent: \"materials/rock.mat.ron\", params: ( moss_amount: 0.4 ) )",
    );
    gpu.update_until("rock_mossy's Modified", 300, |w| {
        w.resource::<Assets<Rock>>()
            .get(&mossy)
            .unwrap()
            .moss_amount
            == 0.4
    });
    assert!(
        modified(&gpu, &mossy),
        "missing the child's AssetEvent::Modified"
    );

    // (2) Parent modified → the child reloads (inherits the new color).
    gpu.world_mut().resource_mut::<Events>().0.clear();
    let new_tint = "Srgba(0.2, 0.3, 0.9, 1.0)";
    fs.modify(
        "materials/rock.mat.ron",
        &rock_src.replace("Srgba(0.62, 0.58, 0.52, 1.0)", new_tint),
    );
    let want: LinearRgba = Srgba::new(0.2, 0.3, 0.9, 1.0).into();
    gpu.update_until("the child to reload with the parent", 300, |w| {
        w.resource::<Assets<Rock>>().get(&mossy).unwrap().tint == want
    });
    assert!(modified(&gpu, &rock), "missing the parent's Modified");
    assert!(modified(&gpu, &mossy), "the parent should reload the child");
    assert_eq!(
        gpu.world()
            .resource::<Assets<Rock>>()
            .get(&mossy)
            .unwrap()
            .moss_amount,
        0.4,
        "the child's own value is kept"
    );

    // (3) Pipeline counter by prefix.
    let h = rock.clone();
    let (_, counts) = gpu.render_preview_probe(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |w, a| {
            w.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
        },
        |gpu| {
            let render = gpu.app().get_sub_app(RenderApp).unwrap();
            let snap = pipelines::snapshot(render.world());
            (
                snap.count("prism_material_rock_main"),
                snap.count("prism_material_rock_prepass"),
                snap.count("prism_material_nothing_"),
            )
        },
    );
    println!(
        "rock pipelines: main {}, prepass/shadow {}",
        counts.0, counts.1
    );
    assert!(counts.0 >= 1 && counts.1 >= 1, "{counts:?}");
    assert_eq!(counts.2, 0);
}
