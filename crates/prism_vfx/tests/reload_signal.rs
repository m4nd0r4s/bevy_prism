//! The reload signal for a `.vfx.ron` (prism-az1.127): `PrismAssetReloaded` for a reload that
//! worked, one for a file that does not parse, one for the fix. It comes from `prism_asset` and
//! `prism_vfx`; the inspector is not involved.
//!
//! The effect is a temporary file in the crate's `assets/vfx/` (removed at the end).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_asset::save::{FileStore, MatSaveStore};
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::{ParticleCurve, ParticleGradient};

#[derive(ParticleLayout, Clone, Copy, Debug, PartialEq)]
struct Ember {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(rotation)]
    spin: f32,
    heat: f32,
    #[particle(cold)]
    tag: u32,
    jitter: Vec2,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(layout = Ember, shader = "vfx/embers.wesl", capacity = 4096, name = "embers")]
struct Embers {
    #[param]
    lift: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    color_over_life: ParticleGradient,
}

const FILE: &str = r#"(
    duration: 1.0,
    emitters: {
        "core": (
            module: (type: "embers", params: (lift: 1.5)),
            capacity: 256,
            spawn: [Burst(at: 0.0, count: 10)],
            max_lifetime: 3.0,
        ),
    },
)
"#;

#[derive(Resource, Default)]
struct Signals(Vec<prism_asset::PrismAssetReloaded>);

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            1.0 / 60.0,
        )))
        .insert_resource(MatSaveStore(Arc::new(FileStore { root: dir() })))
        .init_resource::<Signals>()
        .add_systems(
            Last,
            |mut r: MessageReader<prism_asset::PrismAssetReloaded>, mut o: ResMut<Signals>| {
                o.0.extend(r.read().cloned());
            },
        )
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module_data::<Embers>();
    gpu.set_frame_budget(3000);
}

fn reload_and_take(
    gpu: &mut GpuTestContext,
    path: &'static str,
) -> Vec<prism_asset::PrismAssetReloaded> {
    gpu.world().resource::<AssetServer>().reload(path);
    gpu.update_until("a reload message", 900, |w| {
        !w.resource::<Signals>().0.is_empty()
    });
    gpu.update_n(10);
    std::mem::take(&mut gpu.world_mut().resource_mut::<Signals>().0)
}

#[prism_test]
fn a_vfx_reload_is_one_message_ok_then_an_error_then_ok(gpu: &mut GpuTestContext) {
    use prism_asset::{PrismAssetKind, PrismAssetReloaded};
    setup(gpu);
    let path = dir().join("vfx/tmp_signal.vfx.ron");
    std::fs::write(&path, FILE).unwrap();
    let _cleanup = Temp(path.clone());
    let h: Handle<Vfx> = gpu
        .world()
        .resource::<AssetServer>()
        .load("vfx/tmp_signal.vfx.ron");
    let id = h.id();
    gpu.update_until("the Vfx to load", 900, move |w: &mut World| {
        w.resource::<Assets<Vfx>>().contains(id)
    });
    gpu.update_n(5);
    assert!(
        gpu.world().resource::<Signals>().0.is_empty(),
        "the first load is not a reload"
    );
    std::fs::write(&path, FILE.replace("lift: 1.5", "lift: 2.5")).unwrap();
    let got = reload_and_take(gpu, "vfx/tmp_signal.vfx.ron");
    assert_eq!(
        got,
        vec![PrismAssetReloaded::ok(
            "vfx/tmp_signal.vfx.ron",
            PrismAssetKind::Vfx
        )]
    );
    std::fs::write(&path, "( duration: ").unwrap();
    let got = reload_and_take(gpu, "vfx/tmp_signal.vfx.ron");
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].kind, PrismAssetKind::Vfx);
    assert!(got[0].result.is_err(), "{got:#?}");
    std::fs::write(&path, FILE.replace("lift: 1.5", "lift: 3.5")).unwrap();
    let got = reload_and_take(gpu, "vfx/tmp_signal.vfx.ron");
    assert_eq!(
        got,
        vec![PrismAssetReloaded::ok(
            "vfx/tmp_signal.vfx.ron",
            PrismAssetKind::Vfx
        )]
    );
}
