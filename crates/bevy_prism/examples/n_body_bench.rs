//! Benchmark isolado N-Body: Direct, Tiled-256, Tiled-256x2 e Tiled-256x4.
//!
//! Defaults rápidos: 5k/25k/50k corpos, 4 frames de warmup e 12 amostras.
//! Configure com N_BODY_BENCH_SIZES, N_BODY_BENCH_VARIANTS,
//! N_BODY_BENCH_WARMUP e N_BODY_BENCH_SAMPLES.
//!
//! Exemplos:
//!   cargo run --release -p bevy_prism --example n_body_bench
//!   N_BODY_BENCH_SIZES=50000 N_BODY_BENCH_WARMUP=2 N_BODY_BENCH_SAMPLES=7 cargo run --release -p bevy_prism --example n_body_bench
//!   N_BODY_BENCH_VARIANTS=direct,tiled256x2,tiled256x4 cargo run --release -p bevy_prism --example n_body_bench
//!   N_BODY_BENCH_SIZES=1000,5000,10000,25000,50000 N_BODY_BENCH_WARMUP=10 N_BODY_BENCH_SAMPLES=30 cargo run --release -p bevy_prism --example n_body_bench

use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use bevy_prism::prelude::*;

const G: f32 = 1.0;
const SOFTENING: f32 = 0.5;
const DT: f32 = 1.0 / 60.0;
const TIME_SCALE: f32 = 2.0;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/n_body.wesl")]
struct NBodyStep {
    #[storage(ping_pong)]
    positions: DoubleBuffer<Vec4>,
    #[storage(ping_pong)]
    velocities: DoubleBuffer<Vec4>,
    #[storage(write)]
    instances: GpuBuffer<InstanceTransform>,
    #[uniform]
    dt: f32,
    #[uniform]
    gravitational_constant: f32,
    #[uniform]
    softening: f32,
    #[uniform]
    body_count: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/n_body_tiled_256.wesl")]
struct NBodyTiled256Step {
    #[storage(ping_pong)]
    positions: DoubleBuffer<Vec4>,
    #[storage(ping_pong)]
    velocities: DoubleBuffer<Vec4>,
    #[storage(write)]
    instances: GpuBuffer<InstanceTransform>,
    #[uniform]
    dt: f32,
    #[uniform]
    gravitational_constant: f32,
    #[uniform]
    softening: f32,
    #[uniform]
    body_count: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/n_body_tiled256x2.wesl")]
struct NBodyTiled256x2Step {
    #[storage(ping_pong)]
    positions: DoubleBuffer<Vec4>,
    #[storage(ping_pong)]
    velocities: DoubleBuffer<Vec4>,
    #[storage(write)]
    instances: GpuBuffer<InstanceTransform>,
    #[uniform]
    dt: f32,
    #[uniform]
    gravitational_constant: f32,
    #[uniform]
    softening: f32,
    #[uniform]
    body_count: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/n_body_tiled256x4.wesl")]
struct NBodyTiled256x4Step {
    #[storage(ping_pong)]
    positions: DoubleBuffer<Vec4>,
    #[storage(ping_pong)]
    velocities: DoubleBuffer<Vec4>,
    #[storage(write)]
    instances: GpuBuffer<InstanceTransform>,
    #[uniform]
    dt: f32,
    #[uniform]
    gravitational_constant: f32,
    #[uniform]
    softening: f32,
    #[uniform]
    body_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    Direct,
    Tiled256,
    Tiled256x2,
    Tiled256x4,
}

impl Variant {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "direct" => Some(Self::Direct),
            "tiled256" | "tiled-256" => Some(Self::Tiled256),
            "tiled256x2" | "tiled-256x2" | "x2" => Some(Self::Tiled256x2),
            "tiled256x4" | "tiled-256x4" | "x4" => Some(Self::Tiled256x4),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Direct => "Direct",
            Self::Tiled256 => "Tiled-256",
            Self::Tiled256x2 => "Tiled-256 × 2",
            Self::Tiled256x4 => "Tiled-256 × 4",
        }
    }

    fn node_prefix(self) -> &'static str {
        match self {
            Self::Direct => "n_body_direct",
            Self::Tiled256 => "n_body_tiled256",
            Self::Tiled256x2 => "n_body_tiled256x2",
            Self::Tiled256x4 => "n_body_tiled256x4",
        }
    }

    fn targets_per_thread(self) -> u32 {
        match self {
            Self::Tiled256x2 => 2,
            Self::Tiled256x4 => 4,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy)]
struct Case {
    size: u32,
    variant: Variant,
}

struct ActiveCase {
    case: Case,
    entity: Entity,
    last_resolved: u64,
    resolved_frames: u32,
    printed_node_names: bool,
    samples: Vec<f64>,
    // Mantém vivo o buffer usado apenas para dimensionar o dispatch x2/x4.
    _dispatch_buffer: Option<GpuBuffer<u32>>,
}

struct Measurement {
    size: u32,
    variant: Variant,
    median_ms: f64,
    min_ms: f64,
    rate: f64,
}

#[derive(Resource)]
struct Bench {
    cases: Vec<Case>,
    index: usize,
    active: Option<ActiveCase>,
    measurements: Vec<Measurement>,
    warmup: u32,
    sample_count: usize,
}

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn main() {
    let sizes = std::env::var("N_BODY_BENCH_SIZES")
        .ok()
        .map(|value| {
            value
                .split(',')
                .filter_map(|part| part.trim().parse::<u32>().ok())
                .filter(|&n| n > 0)
                .collect::<Vec<_>>()
        })
        .filter(|sizes| !sizes.is_empty())
        .unwrap_or_else(|| vec![5_000, 25_000, 50_000]);

    let variants = std::env::var("N_BODY_BENCH_VARIANTS")
        .ok()
        .map(|value| value.split(',').filter_map(Variant::parse).collect::<Vec<_>>())
        .filter(|variants| !variants.is_empty())
        .unwrap_or_else(|| {
            vec![Variant::Direct, Variant::Tiled256, Variant::Tiled256x2, Variant::Tiled256x4]
        });

    let warmup = env_usize("N_BODY_BENCH_WARMUP", 4).min(u32::MAX as usize) as u32;
    let sample_count = env_usize("N_BODY_BENCH_SAMPLES", 12).max(1);

    let mut cases = Vec::with_capacity(sizes.len() * variants.len());
    for (index, size) in sizes.into_iter().enumerate() {
        if index % 2 == 0 {
            cases.extend(variants.iter().copied().map(|variant| Case { size, variant }));
        } else {
            cases.extend(variants.iter().rev().copied().map(|variant| Case { size, variant }));
        }
    }

    println!(
        "N-Body benchmark: {} casos | warmup={} | amostras/caso={}",
        cases.len(),
        warmup,
        sample_count
    );
    println!("Variantes: {}", variants.iter().map(|v| v.label()).collect::<Vec<_>>().join(", "));

    let window =
        WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() };
    App::new()
        .add_plugins((
            DefaultPlugins.set(window).disable::<WinitPlugin>(),
            ScheduleRunnerPlugin::run_loop(Duration::ZERO),
            PrismPlugins,
        ))
        .insert_resource(PrismTimingSettings { enabled: true, diagnostics: false })
        .insert_resource(Bench {
            cases,
            index: 0,
            active: None,
            measurements: Vec::new(),
            warmup,
            sample_count,
        })
        .add_kernel::<NBodyStep>()
        .add_kernel::<NBodyTiled256Step>()
        .add_kernel::<NBodyTiled256x2Step>()
        .add_kernel::<NBodyTiled256x4Step>()
        .add_systems(Update, (start_case, collect_timings).chain())
        .run();
}

fn start_case(
    mut bench: ResMut<Bench>,
    mut commands: Commands,
    mut gpu: GpuAssets,
    timings: Res<PrismTimings>,
) {
    if bench.active.is_some() {
        return;
    }
    let Some(case) = bench.cases.get(bench.index).copied() else {
        return;
    };

    let (initial_positions, initial_velocities) = create_initial_state(case.size);
    let positions = gpu.double_buffer(initial_positions);
    let velocities = gpu.double_buffer(initial_velocities);
    let instances = gpu.buffer_uninit::<InstanceTransform>(case.size as u64);
    let dt = DT * TIME_SCALE;

    // Para x2/x4, dispatch precisa representar N/T alvos lógicos, não N corpos.
    // O buffer serve como dimensão de dispatch; os dados continuam nos buffers de estado.
    let targets_per_thread = case.variant.targets_per_thread();
    let target_dispatch = if targets_per_thread > 1 {
        Some(gpu.buffer(vec![0u32; case.size.div_ceil(targets_per_thread) as usize]))
    } else {
        None
    };
    let dispatch = if let Some(targets) = target_dispatch.as_ref() {
        Dispatch::per_element(targets)
    } else {
        Dispatch::per_element(&instances)
    };

    let entity = match case.variant {
        Variant::Direct => {
            let sequence = ComputeSequence::new("n_body_direct")
                .step(
                    NBodyStep {
                        positions: positions.clone(),
                        velocities: velocities.clone(),
                        instances: instances.clone(),
                        dt,
                        gravitational_constant: G,
                        softening: SOFTENING,
                        body_count: case.size,
                    },
                    dispatch,
                )
                .swap(&positions)
                .swap(&velocities);
            commands.spawn((sequence, RunEvery::Frame)).id()
        }
        Variant::Tiled256 => {
            let sequence = ComputeSequence::new("n_body_tiled256")
                .step(
                    NBodyTiled256Step {
                        positions: positions.clone(),
                        velocities: velocities.clone(),
                        instances: instances.clone(),
                        dt,
                        gravitational_constant: G,
                        softening: SOFTENING,
                        body_count: case.size,
                    },
                    dispatch,
                )
                .swap(&positions)
                .swap(&velocities);
            commands.spawn((sequence, RunEvery::Frame)).id()
        }
        Variant::Tiled256x2 => {
            let sequence = ComputeSequence::new("n_body_tiled256x2")
                .step(
                    NBodyTiled256x2Step {
                        positions: positions.clone(),
                        velocities: velocities.clone(),
                        instances: instances.clone(),
                        dt,
                        gravitational_constant: G,
                        softening: SOFTENING,
                        body_count: case.size,
                    },
                    dispatch,
                )
                .swap(&positions)
                .swap(&velocities);
            commands.spawn((sequence, RunEvery::Frame)).id()
        }
        Variant::Tiled256x4 => {
            let sequence = ComputeSequence::new("n_body_tiled256x4")
                .step(
                    NBodyTiled256x4Step {
                        positions: positions.clone(),
                        velocities: velocities.clone(),
                        instances: instances.clone(),
                        dt,
                        gravitational_constant: G,
                        softening: SOFTENING,
                        body_count: case.size,
                    },
                    dispatch,
                )
                .swap(&positions)
                .swap(&velocities);
            commands.spawn((sequence, RunEvery::Frame)).id()
        }
    };

    let sample_capacity = bench.sample_count;
    bench.active = Some(ActiveCase {
        case,
        entity,
        last_resolved: timings.frames,
        resolved_frames: 0,
        printed_node_names: false,
        samples: Vec::with_capacity(sample_capacity),
        _dispatch_buffer: target_dispatch,
    });
    println!("\nBenchmarkando {} corpos — {}...", case.size, case.variant.label());
}

fn collect_timings(
    mut bench: ResMut<Bench>,
    timings: Res<PrismTimings>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if timings.supported == Some(false) {
        eprintln!(
            "SKIP: o dispositivo não oferece TIMESTAMP_QUERY; não é possível medir GPU time.");
        
        exit.write(AppExit::Success);
        return;
    }

    let warmup = bench.warmup;
    let sample_count = bench.sample_count;
    let Some(active) = bench.active.as_mut() else {
        if bench.index >= bench.cases.len() {
            print_results(&bench.measurements);
            exit.write(AppExit::Success);
        }
        return;
    };

    if timings.frames == active.last_resolved {
        return;
    }
    active.last_resolved = timings.frames;

    let prefix = active.case.variant.node_prefix();
    let matching_nodes =
        timings.nodes.iter().filter(|node| node.name.starts_with(prefix)).collect::<Vec<_>>();
    if !active.printed_node_names && !matching_nodes.is_empty() {
        println!(
            "Nó GPU confirmado: {:?}", 
           matching_nodes.iter().map(|node| node.name.as_str()).collect::<Vec<_>>())
        ;
        active.printed_node_names = true;
    }
    let gpu_ms: f64 = matching_nodes.iter().map(|node| node.gpu_ms).sum();
    if gpu_ms <= 0.0 {
        return;
    }

    active.resolved_frames += 1;
    if active.resolved_frames > warmup {
        active.samples.push(gpu_ms);
    }
    if active.samples.len() < sample_count {
        return;
    }

    let completed = bench.active.take().unwrap();
    commands.entity(completed.entity).despawn();
    let (median_ms, min_ms) = median_min(completed.samples);
    let interactions =
        f64::from(completed.case.size) * f64::from(completed.case.size.saturating_sub(1));
    let rate = interactions / (median_ms * 1e-3) / 1e9;
    println!(
        "  {}: mediana {:.3} ms; mínimo {:.3} ms; {:.3} Ginterações/s", co
       mpleted.case.variant.label(), me
       dian_ms, mi
        min_ms,
        rate
    
    bench.measurements.push(Measurement {
        size: completed.case.size,
        variant: completed.case.variant,
        median_ms,
        min_ms,
        rate,
    });
    bench.index += 1;

    if bench.index >= bench.cases.len() {
        print_results(&bench.measurements);
        exit.write(AppExit::Success);
    }
}

fn median_min(mut samples: Vec<f64>) -> (f64, f64) {
    samples.sort_by(f64::total_cmp);
    let mid = samples.len() / 2;
    let median =
        if samples.len() % 2 == 0 { (samples[mid - 1] + samples[mid]) * 0.5 } else { samples[mid] };
    (median, samples[0])
}

fn print_results(measurements: &[Measurement]) {
    println!(
        "\n| Corpos | Variante | Mediana (ms) | Mínimo (ms) | Ginterações/s | Speedup vs Direct |");
    
    println!("|---:|---|---:|---:|---:|---:|");
    for measurement in measurements {
        let direct = measurements
            .iter()
            .find(|other| other.size == measurement.size && other.variant == Variant::Direct)
            .map(|other| other.median_ms);
        let speedup = direct
            .map(|ms| format!("{:.2}×", ms / measurement.median_ms)).
            unwrap_or_else(|| "—".to_string());
        println!(
            "| {} | {} | {:.3} | {:.3} | {:.3} | {} |",
            measurement.size,
            measurement.variant.label(),
            measurement.median_ms,
            measurement.min_ms,
            measurement.rate,
            speedup
        );
    }
    println!("\nSpeedup > 1 significa que a variante foi mais rápida que Direct.");
    println!(
        "Configuração: {} warmup + {} amostras por caso.", e
       nv_usize("N_BODY_BENCH_WARMUP", 4), e
       nv_usize("N_BODY_BENCH_SAMPLES", 12));
    
}

fn create_initial_state(body_count: u32) -> (Vec<Vec4>, Vec<Vec4>) {
    let mut positions = Vec::with_capacity(body_count as usize);
    let mut velocities = Vec::with_capacity(body_count as usize);
    positions.push(Vec4::new(0.0, 0.0, 0.0, 500.0));
    velocities.push(Vec4::ZERO);
    for i in 1..body_count {
        let t = i as f32 / (body_count - 1).max(1) as f32;
        let angle = i as f32 * 2.39996323;
        let radius = 8.0 + t * 65.0;
        let mass = 0.3 + (i % 7) as f32 * 0.12;
        let x = radius * angle.cos();
        let z = radius * angle.sin();
        let speed = (G * 500.0 / radius).sqrt();
        positions.push(Vec4::new(x, 0.0, z, mass));
        velocities.push(Vec4::new(-angle.sin() * speed, 0.0, angle.cos() * speed, 0.0));
    }
    (positions, velocities)
}
