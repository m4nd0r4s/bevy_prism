//! Recovery do device com erros **reais** (bead E2_REC; spike F):
//!
//! - `device_lost`: `wgpu::Device::destroy()` → `ErrorType::DeviceLost`;
//! - `validation`: um job `RunOnce` com 1 000 000 de workgroups (> 65535) → `ErrorType::Validation`.
//!
//! Carga estilo boids: `RecSeed` (`RunOnce` + `RerunOnRecovery`) semeia 100k partículas num
//! buffer **só-GPU**; `RecClear` + `RecStep` rodam todo frame e contam as partículas válidas
//! (`magic == params[0]`, onde `params` tem cópia na CPU). Um `CpuMirror` (readback do Prism)
//! acompanha o contador. Depois do erro, o teste exige:
//!
//! 1. um `GpuStateLost` com o buffer das partículas em `gpu_only_buffers` (e sem `params`);
//! 2. o device recriado (`GpuDeviceGeneration` avançou) e nenhum pânico (readback incluído);
//! 3. o `RecSeed` rodou de novo e a contagem voltou a `N` (o que exige `params` re-enviado e as
//!    partículas re-semeadas), com o tick a avançar: a simulação continua;
//! 4. `params` lido de volta é igual ao original (`keep_cpu_copy`).
//!
//! Sem adapter (ou com `PRISM_SKIP_GPU=1`) imprime `SKIP`.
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

/// `(tick, válidas)` do último readback.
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
        println!("SKIP {name}: sem adapter de GPU");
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

    // Fase A: a simulação estabiliza.
    let healthy = |w: &mut World| stats(w).is_some_and(|(t, c, _)| t > 0 && c == N);
    let f = gpu.update_until("a simulação inicial", 900, healthy);
    let (t0, _, age) = stats(gpu.world_mut()).unwrap();
    println!(
        "[{name}] adapter {}: {N} partículas válidas no frame {f} (tick {t0}, frame_age {age})",
        gpu.adapter_name()
    );
    let gen_before = gpu.world().resource::<GpuDeviceGeneration>().get();

    // Erro real.
    match mode {
        Mode::DeviceLost => {
            let device = gpu.world().resource::<RenderDevice>().clone();
            destroy_device(&device);
            println!(
                "[{name}] wgpu::Device::destroy() no frame {}",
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
                "[{name}] job com 1 000 000 de workgroups no frame {}",
                gpu.world().resource::<FrameCount>().0
            );
        }
    }
    let lost_at = gpu.world().resource::<FrameCount>().0;

    // Fase B: GpuStateLost, device novo, seed de novo e contagem completa com tick novo.
    let frames = gpu.update_until("a recuperação", 900, |w| {
        let lost = !w.resource::<Log>().lost.is_empty();
        let generation = w.resource::<GpuDeviceGeneration>().get();
        let seeds = w.resource::<Log>().seed_runs;
        lost && generation > gen_before
            && seeds >= 2
            && stats(w).is_some_and(|(t, c, _)| t > lost_at + 2 && c == N)
    });
    let (t1, c1, age1) = stats(gpu.world_mut()).unwrap();
    // Mais 30 frames: continua estável.
    gpu.update_n(30);
    let (t2, c2, _) = stats(gpu.world_mut()).unwrap();

    let log = gpu.world().resource::<Log>();
    let ev = log.lost[0].clone();
    let n_lost = log.lost.len();
    let seed_runs = log.seed_runs;
    let st = gpu.world().resource::<GpuRecoveryState>().clone();
    let generation = gpu.world().resource::<GpuDeviceGeneration>().get();
    println!(
        "[{name}] GpuStateLost {{ error: {:?}, recovery: {}, gpu_only_buffers: {} }} ({n_lost} mensagem(ns)); \
         recuperações {}, residuais {}, geração do device {gen_before} → {generation}",
        ev.error,
        ev.recovery,
        ev.gpu_only_buffers.len(),
        st.recoveries(),
        st.residual_errors(),
    );
    println!(
        "[{name}] recuperado em {frames} frames: tick {t1}, {c1} válidas (frame_age {age1}); \
         +30 frames: tick {t2}, {c2} válidas; RecSeed rodou {seed_runs}×"
    );
    let params_back = gpu.read(&params);

    let mut fails = Vec::new();
    if !ev.gpu_only_buffers.contains(&particles.id()) {
        fails.push("partículas (só-GPU) fora de gpu_only_buffers".to_string());
    }
    if ev.gpu_only_buffers.contains(&params.id()) {
        fails.push("params (keep_cpu_copy) marcado como só-GPU".into());
    }
    if st.recoveries() != 1 {
        fails.push(format!("{} recuperações (esperado 1)", st.recoveries()));
    }
    if c2 != N || t2 <= t1 {
        fails.push(format!("simulação parou: tick {t1}→{t2}, válidas {c2}"));
    }
    if params_back != [MAGIC, 0, 0, 0] {
        fails.push(format!("params voltou {params_back:?}"));
    }
    if seed_runs != 2 {
        fails.push(format!("RecSeed rodou {seed_runs}× (esperado 2)"));
    }
    if fails.is_empty() {
        println!(
            "PASS {name}: recuperou de {:?} real e a carga continuou",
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
