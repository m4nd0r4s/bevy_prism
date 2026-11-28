//! Harness de hot reload (prism-sjr.19, `docs/phase-4-design.md` §6.1-6.2): um `.mat.ron`
//! modificado pela fonte em memória chega como `AssetEvent::Modified`, o pai recarrega o filho
//! (dependência de loader, B6) e o contador de pipelines conta por prefixo de label.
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
        println!("SKIP hot_smoke: sem adapter de GPU");
        return;
    };
    common::setup(gpu.app());
    gpu.app()
        .init_resource::<Events>()
        .add_systems(PostUpdate, collect.after(bevy::asset::AssetEventSystems));
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    // Os arquivos de `assets/` foram copiados para a memória.
    let rock_src = fs
        .read("materials/rock.mat.ron")
        .expect("copiado de assets/");
    let rock = load(&mut gpu, "materials/rock.mat.ron");
    let mossy = load(&mut gpu, "materials/rock_mossy.mat.ron");
    gpu.world_mut().resource_mut::<Events>().0.clear();

    // (1) O próprio arquivo modificado → `Modified` e o valor novo.
    fs.modify(
        "materials/rock_mossy.mat.ron",
        "( parent: \"materials/rock.mat.ron\", params: ( moss_amount: 0.4 ) )",
    );
    gpu.update_until("o Modified do rock_mossy", 300, |w| {
        w.resource::<Assets<Rock>>()
            .get(&mossy)
            .unwrap()
            .moss_amount
            == 0.4
    });
    assert!(
        modified(&gpu, &mossy),
        "faltou AssetEvent::Modified do filho"
    );

    // (2) O pai modificado → o filho recarrega (herda a cor nova).
    gpu.world_mut().resource_mut::<Events>().0.clear();
    let new_tint = "Srgba(0.2, 0.3, 0.9, 1.0)";
    fs.modify(
        "materials/rock.mat.ron",
        &rock_src.replace("Srgba(0.62, 0.58, 0.52, 1.0)", new_tint),
    );
    let want: LinearRgba = Srgba::new(0.2, 0.3, 0.9, 1.0).into();
    gpu.update_until("o filho recarregar com o pai", 300, |w| {
        w.resource::<Assets<Rock>>().get(&mossy).unwrap().tint == want
    });
    assert!(modified(&gpu, &rock), "faltou o Modified do pai");
    assert!(modified(&gpu, &mossy), "o pai deveria recarregar o filho");
    assert_eq!(
        gpu.world()
            .resource::<Assets<Rock>>()
            .get(&mossy)
            .unwrap()
            .moss_amount,
        0.4,
        "o valor do próprio filho continua"
    );

    // (3) Contador de pipelines por prefixo.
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
                snap.count("prism_material_nada_"),
            )
        },
    );
    println!(
        "pipelines rock: main {}, prepass/sombra {}",
        counts.0, counts.1
    );
    assert!(counts.0 >= 1 && counts.1 >= 1, "{counts:?}");
    assert_eq!(counts.2, 0);
}
