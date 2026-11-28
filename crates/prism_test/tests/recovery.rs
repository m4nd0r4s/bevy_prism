//! Device recovery with **real** errors (bead E2_REC; spike F):
//!
//! - `device_lost`: `wgpu::Device::destroy()` → `ErrorType::DeviceLost`;
//! - `validation`: a `RunOnce` job with 1,000,000 workgroups (> 65535) → `ErrorType::Validation`.
//!
//! Boids-style load: `RecSeed` (`RunOnce` + `RerunOnRecovery`) seeds 100k particles in a
//! **GPU-only** buffer; `RecClear` + `RecStep` run every frame and count the valid particles
//! (`magic == params[0]`, where `params` has a CPU copy). A `CpuMirror` (Prism's readback) tracks
//! the counter. After the error, the test requires:
//!
//! 1. a `GpuStateLost` with the particle buffer in `gpu_only_buffers` (and without `params`);
//! 2. the device recreated (`GpuDeviceGeneration` advanced) and no panic (readback included);
//! 3. `RecSeed` ran again and the count went back to `N` (which requires `params` re-uploaded and
//!    the particles re-seeded), with the tick advancing: the simulation goes on;
//! 4. `params` read back equals the original (`keep_cpu_copy`).
//!
//! Without an adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP`.
//!
//!   cargo test -p prism_test --test recovery

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use prism_bevy_compat::error::{RenderDevice, destroy_device};
use prism_compute::prelude::*;
use prism_gpu::recovery::{RenderErrorHandler, always_recover};
use prism_gpu::{
    CpuMirror, GpuBuffer, GpuDeviceGeneration, GpuRecoveryState, GpuStateLost, GpuTypeAppExt,
    gpu_type,
};
use prism_test::GpuTestContext;

const N: u32 = 100_000;
const MAGIC: u32 = 0xB01D5;

#[gpu_type(module = "rtest::particle", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub pos: Vec2,
    pub vel: Vec2,
    pub magic: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/rec_seed.wesl")]
struct RecSeed {
    #[storage(write)]
    particles: GpuBuffer<Particle>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/rec_clear.wesl")]
struct RecClear {
    #[storage(write)]
    stats: GpuBuffer<u32>,
    #[uniform]
    tick: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/rec_step.wesl")]
struct RecStep {
    #[storage(read_write)]
    particles: GpuBuffer<Particle>,
    #[storage(read)]
    params: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/rec_bad.wesl")]
struct RecBad {
    #[storage(write)]
    sink: GpuBuffer<u32>,
}

#[derive(Resource, Default)]
struct Log {
    lost: Vec<GpuStateLost>,
    seed_runs: u32,
}

#[derive(Component)]
struct SeedJob;

fn collect(
    mut lost: MessageReader<GpuStateLost>,
    seeds: Query<(), (With<SeedJob>, Added<Paused>)>,
    mut log: ResMut<Log>,
) {
    log.lost.extend(lost.read().cloned());
    log.seed_runs += seeds.iter().count() as u32;
}

fn tick(frame: Res<FrameCount>, mut q: Query<&mut RecClear>) {
    for mut k in &mut q {
        k.tick = frame.0;
    }
}

/// `(tick, valid)` from the last readback.
fn stats(world: &mut World) -> Option<(u32, u32, u32)> {
    let mut q = world.query::<&CpuMirror<u32>>();
    let m = q.iter(world).next()?;
    let v = m.latest()?;
    Some((v[0], v[1], m.frame_age()))
}

enum Mode {
    DeviceLost,
    Validation,
}

fn scenario(mode: Mode) -> Result<(), String> {
    let name = match mode {
        Mode::DeviceLost => "device_lost",
        Mode::Validation => "validation",
    };
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return Ok(());
    };
    gpu.set_frame_budget(900);
    gpu.app()
        .insert_resource(RenderErrorHandler(always_recover))
        .init_resource::<Log>()
        .register_gpu_type::<Particle>()
        .add_systems(Update, (collect, tick));
    gpu.add_kernel::<RecSeed>()
        .add_kernel::<RecClear>()
        .add_kernel::<RecStep>()
        .add_kernel::<RecBad>();

    let particles = gpu.buffer_uninit::<Particle>(N as u64);
    let params = gpu.buffer(vec![MAGIC, 0, 0, 0]);
    let stats_buf = gpu.buffer_uninit::<u32>(2);
    gpu.spawn((
        RecSeed {
            particles: particles.clone(),
        },
        Dispatch::per_element(&particles),
        RunOnce,
        RerunOnRecovery,
        JobOrder(-2),
        SeedJob,
    ));
    gpu.spawn((
        RecClear {
            stats: stats_buf.clone(),
            tick: 0,
        },
        Dispatch::threads(1),
        JobOrder(-1),
    ));
    gpu.spawn((
        RecStep {
            particles: particles.clone(),
            params: params.clone(),
            stats: stats_buf.clone(),
        },
        Dispatch::per_element(&particles),
    ));
    gpu.spawn(CpuMirror::new(&stats_buf));

    // Phase A: the simulation stabilizes.
    let healthy = |w: &mut World| stats(w).is_some_and(|(t, c, _)| t > 0 && c == N);
    let f = gpu.update_until("the initial simulation", 900, healthy);
    let (t0, _, age) = stats(gpu.world_mut()).unwrap();
    println!(
        "[{name}] adapter {}: {N} valid particles at frame {f} (tick {t0}, frame_age {age})",
        gpu.adapter_name()
    );
    let gen_before = gpu.world().resource::<GpuDeviceGeneration>().get();

    // Real error.
    match mode {
        Mode::DeviceLost => {
            let device = gpu.world().resource::<RenderDevice>().clone();
            destroy_device(&device);
            println!(
                "[{name}] wgpu::Device::destroy() at frame {}",
                gpu.world().resource::<FrameCount>().0
            );
        }
        Mode::Validation => {
            let sink = gpu.buffer_uninit::<u32>(1);
            gpu.spawn((
                RecBad { sink },
                Dispatch::workgroups(UVec3::new(1_000_000, 1, 1)),
                RunOnce,
            ));
            println!(
                "[{name}] job with 1,000,000 workgroups at frame {}",
                gpu.world().resource::<FrameCount>().0
            );
        }
    }
    let lost_at = gpu.world().resource::<FrameCount>().0;

    // Phase B: GpuStateLost, new device, seed again and full count with a new tick.
    let frames = gpu.update_until("the recovery", 900, |w| {
        let lost = !w.resource::<Log>().lost.is_empty();
        let generation = w.resource::<GpuDeviceGeneration>().get();
        let seeds = w.resource::<Log>().seed_runs;
        lost && generation > gen_before
            && seeds >= 2
            && stats(w).is_some_and(|(t, c, _)| t > lost_at + 2 && c == N)
    });
    let (t1, c1, age1) = stats(gpu.world_mut()).unwrap();
    // 30 more frames: still stable.
    gpu.update_n(30);
    let (t2, c2, _) = stats(gpu.world_mut()).unwrap();

    let log = gpu.world().resource::<Log>();
    let ev = log.lost[0].clone();
    let n_lost = log.lost.len();
    let seed_runs = log.seed_runs;
    let st = gpu.world().resource::<GpuRecoveryState>().clone();
    let generation = gpu.world().resource::<GpuDeviceGeneration>().get();
    println!(
        "[{name}] GpuStateLost {{ error: {:?}, recovery: {}, gpu_only_buffers: {} }} ({n_lost} message(s)); \
         recoveries {}, residuals {}, device generation {gen_before} → {generation}",
        ev.error,
        ev.recovery,
        ev.gpu_only_buffers.len(),
        st.recoveries(),
        st.residual_errors(),
    );
    println!(
        "[{name}] recovered in {frames} frames: tick {t1}, {c1} valid (frame_age {age1}); \
         +30 frames: tick {t2}, {c2} valid; RecSeed ran {seed_runs}×"
    );
    let params_back = gpu.read(&params);

    let mut fails = Vec::new();
    if !ev.gpu_only_buffers.contains(&particles.id()) {
        fails.push("particles (GPU-only) missing from gpu_only_buffers".to_string());
    }
    if ev.gpu_only_buffers.contains(&params.id()) {
        fails.push("params (keep_cpu_copy) marked as GPU-only".into());
    }
    if st.recoveries() != 1 {
        fails.push(format!("{} recoveries (expected 1)", st.recoveries()));
    }
    if c2 != N || t2 <= t1 {
        fails.push(format!("simulation stopped: tick {t1}→{t2}, valid {c2}"));
    }
    if params_back != [MAGIC, 0, 0, 0] {
        fails.push(format!("params came back as {params_back:?}"));
    }
    if seed_runs != 2 {
        fails.push(format!("RecSeed ran {seed_runs}× (expected 2)"));
    }
    if fails.is_empty() {
        println!(
            "PASS {name}: recovered from a real {:?} and the load continued",
            ev.error
        );
        Ok(())
    } else {
        Err(format!("FAIL {name}: {}", fails.join("; ")))
    }
}

fn main() {
    let mut failed = false;
    for mode in [Mode::DeviceLost, Mode::Validation] {
        if let Err(e) = scenario(mode) {
            println!("{e}");
            failed = true;
        }
    }
    if failed {
        std::process::exit(1);
    }
}
