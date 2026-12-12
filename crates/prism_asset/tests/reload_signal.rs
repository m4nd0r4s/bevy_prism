//! The reload signal (prism-az1.127): `PrismAssetReloaded` for a surface material (`.mat.ron`) and
//! its shader (`.wesl`), on the in-memory hot reload harness. Nothing here uses the inspector: the
//! message comes from `prism_asset` itself.
//!
//!   cargo test -p prism_asset --test reload_signal

mod common;

use bevy::asset::LoadState;
use bevy::prelude::*;
use common::Rock;
use prism_asset::{PrismAssetKind, PrismAssetReloaded};
use prism_shader::ShaderGate;
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets};

#[derive(Resource, Default)]
struct Signals(Vec<PrismAssetReloaded>);

fn collect(mut r: MessageReader<PrismAssetReloaded>, mut out: ResMut<Signals>) {
    out.0.extend(r.read().cloned());
}

fn rig(name: &str) -> Option<(GpuTestContext, HotAssets, Handle<Rock>)> {
    let mut gpu = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    })
    .or_else(|| {
        println!("SKIP {name} (no GPU adapter)");
        None
    })?;
    common::setup(gpu.app());
    gpu.app()
        .init_resource::<Signals>()
        .add_systems(Last, collect);
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    let h: Handle<Rock> = gpu
        .world()
        .resource::<AssetServer>()
        .load("materials/rock.mat.ron".to_string());
    let id = h.id().untyped();
    gpu.update_until("rock", 600, |w| {
        let s = w.resource::<AssetServer>();
        !matches!(s.load_state(id), LoadState::Failed(_)) && s.is_loaded_with_dependencies(id)
    });
    // A pipeline for the gate to protect (the shader belongs to a drawn material).
    let hh = h.clone();
    let _ = gpu.preview_begin(
        prism_test::PreviewScene::Sphere,
        &prism_test::PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                MeshMaterial3d(hh),
                a.transforms[0],
            ));
        },
    );
    gpu.update_n(5);
    gpu.world_mut().resource_mut::<Signals>().0.clear();
    Some((gpu, fs, h))
}

fn take(gpu: &mut GpuTestContext) -> Vec<PrismAssetReloaded> {
    std::mem::take(&mut gpu.world_mut().resource_mut::<Signals>().0)
}

fn wait_for(gpu: &mut GpuTestContext, what: &str, n: usize) -> Vec<PrismAssetReloaded> {
    gpu.update_until(what, 300, |w| w.resource::<Signals>().0.len() >= n);
    gpu.update_n(10);
    take(gpu)
}

#[test]
fn a_material_file_reload_is_one_message_ok_then_an_error_then_ok() {
    let Some((mut gpu, fs, _h)) = rig("signal_material") else {
        return;
    };
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("moss_amount: 0.6", "moss_amount: 0.1"),
    );
    let got = wait_for(&mut gpu, "the reload message", 1);
    assert_eq!(
        got,
        vec![PrismAssetReloaded::ok(
            "materials/rock.mat.ron",
            PrismAssetKind::SurfaceMaterial
        )],
        "exactly one message for one reload"
    );
    // A file that does not parse.
    fs.modify("materials/rock.mat.ron", "( this is not ron");
    let got = wait_for(&mut gpu, "the failed reload", 1);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].path, "materials/rock.mat.ron");
    assert_eq!(got[0].kind, PrismAssetKind::SurfaceMaterial);
    assert!(
        got[0]
            .result
            .as_ref()
            .unwrap_err()
            .contains("Expected colon"),
        "the loader's own message, no Bevy prefix: {got:#?}"
    );
    // Fixed.
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("moss_amount: 0.6", "moss_amount: 0.2"),
    );
    let got = wait_for(&mut gpu, "the fixed reload", 1);
    assert_eq!(
        got,
        vec![PrismAssetReloaded::ok(
            "materials/rock.mat.ron",
            PrismAssetKind::SurfaceMaterial
        )]
    );
}

#[test]
fn a_shader_reload_is_ok_when_the_gate_accepts_and_an_error_when_it_rolls_back() {
    let Some((mut gpu, fs, _h)) = rig("signal_shader") else {
        return;
    };
    let src = fs.read("materials/rock.wesl").unwrap();
    // Rejected: the gate keeps the last good source.
    fs.modify(
        "materials/rock.wesl",
        &src.replace("s.roughness = 0.6;", "s.roughness = ;"),
    );
    gpu.update_until("the gate to reject", 300, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    gpu.update_n(15);
    let got = take(&mut gpu);
    assert_eq!(
        got.len(),
        1,
        "the rollback's echo is not a reload: {got:#?}"
    );
    assert_eq!(got[0].path, "materials/rock.wesl");
    assert_eq!(got[0].kind, PrismAssetKind::Shader);
    assert!(got[0].result.is_err(), "{got:#?}");
    // Accepted.
    fs.modify(
        "materials/rock.wesl",
        &src.replace("s.roughness = 0.6;", "s.roughness = 0.3;"),
    );
    let got = wait_for(&mut gpu, "the accepted shader", 1);
    assert_eq!(
        got,
        vec![PrismAssetReloaded::ok(
            "materials/rock.wesl",
            PrismAssetKind::Shader
        )]
    );
}
