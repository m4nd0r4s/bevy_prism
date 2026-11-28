//! Readback cost measurement (bead RBPERF): a kernel writes 1M `u32` per frame; with
//! `PRISM_READBACK=1`, a `CpuMirror` reads the whole buffer back every frame.
//!
//!   PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=2000 cargo run --release -p bevy_prism --example readback_bench
//!   PRISM_READBACK=1 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=2000 cargo run --release -p bevy_prism --example readback_bench
//!
//! With `PRISM_HEADLESS=1`, runs windowless with no frame cap (measures the real cost, without
//! the compositor's cadence). `PRISM_READBACK_BACKEND=bevy` uses Bevy's `Readback` instead of
//! Prism's own readback. Results in `docs/perf/readback.md`.
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;

const LEN: u32 = 1 << 20;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/readback_bench.wesl")]
struct Fill {
    #[storage(write)]
    data: GpuBuffer<u32>,
    #[uniform]
    tick: u32,
}

fn main() -> AppExit {
    let mut app = App::new();
    if std::env::var("PRISM_READBACK_BACKEND").is_ok_and(|v| v == "bevy") {
        app.insert_resource(bevy_prism::gpu::ReadbackBackend::Bevy);
    }
    if std::env::var("PRISM_HEADLESS").is_ok_and(|v| v == "1") {
        let window = WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..default()
        };
        app.add_plugins((
            DefaultPlugins.set(window).disable::<WinitPlugin>(),
            ScheduleRunnerPlugin::run_loop(Duration::ZERO),
        ));
    } else {
        app.add_plugins(DefaultPlugins);
    }
    app.add_plugins((PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Fill>()
        .add_systems(Startup, setup)
        .add_systems(Update, (tick, verify))
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut check: ResMut<ExampleCheck>) {
    let data = gpu.buffer_uninit::<u32>(LEN as u64);
    commands.spawn((Fill { data: data.clone(), tick: 0 }, Dispatch::per_element(&data)));
    if std::env::var("PRISM_READBACK").is_ok_and(|v| v == "1") {
        commands.spawn(CpuMirror::new(&data));
    } else {
        check.set(true, "no readback (baseline)");
    }
    commands.spawn(Camera2d);
}

fn tick(mut kernels: Query<&mut Fill>) {
    kernels.iter_mut().for_each(|mut k| k.tick += 1);
}

/// `data[i] = tick + i`: checks the size and consistency of the buffer that was read.
fn verify(mirror: Option<Single<Ref<CpuMirror<u32>>>>, mut check: ResMut<ExampleCheck>) {
    let Some(m) = mirror else { return };
    let Some(v) = m.latest().filter(|_| m.is_changed()) else { return };
    let ok = v.len() == LEN as usize
        && (0..LEN).step_by(4099).all(|i| v[i as usize] == v[0].wrapping_add(i));
    check.set(
        ok && v[0] > 0,
        format!("{} reads of {} u32; data[0] = {}", m.updates(), v.len(), v[0]),
    );
}
