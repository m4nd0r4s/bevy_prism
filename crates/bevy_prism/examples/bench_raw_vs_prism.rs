//! X6: Prism's cost against the same compute written by hand in Bevy 0.20.
//!
//! The workload is the boids step from the `boids` example (100 thousand boids; clear the 1024²
//! image and the grid, bin into the grid, simulate), with the **same** WESL (`shaders/boids.wesl`)
//! and the same dispatch sizes in both modes:
//!
//! - `raw`: the hand-written reference, in the style of Bevy's `compute_shader_game_of_life.rs`:
//!   `RenderStartup` (layout + 4 pipelines with shader defs), `PrepareBindGroups` (cached bind
//!   group, uniform rewritten every frame) and a system in the `RenderGraph` schedule before
//!   `camera_driver`. The shader is `boids.wesl` with the `import`s replaced by hand-written
//!   declarations.
//! - `prism`: `#[derive(Kernel)]` + 4 jobs (as in the `boids` example).
//! - `empty`: the same plugins as `raw`, no compute (the frame floor).
//! - `idle`: `PrismHeadlessPlugin` with no jobs at all (the fixed cost of Prism's plugins).
//! - `nocompute`: the `empty` plugins + `PrismShaderPlugin` + `PrismGpuPlugin` (without
//!   `PrismComputePlugin` or `prism_std`); `idle − nocompute` is the cost of compute with no
//!   jobs.
//!
//! Windowless (headless, no pipelined rendering): the frame time is CPU (main world + extract +
//! render world) and the GPU does not set the pace. With `PRISM_BENCH_GPU=1`, measures GPU time
//! with timestamp queries: in `raw`, at the start and end of the compute pass (the 3 dispatches);
//! in `prism`, through `PrismTimings` (sum of the nodes; with timings enabled, one pass per
//! dispatch). Results in `docs/perf/overhead.md`.
//!
//!   cargo run --release -p bevy_prism --example bench_raw_vs_prism            # all modes, 3 runs
//!   cargo run --release -p bevy_prism --example bench_raw_vs_prism -- raw     # a single mode
//!
//! This example uses Bevy's internal APIs on purpose (it is the reference without Prism).
use std::borrow::Cow;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::app::ScheduleRunnerPlugin;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::CameraPlugin;
use bevy::core_pipeline::CorePipelinePlugin;
use bevy::core_pipeline::schedule::camera_driver;
use bevy::mesh::MeshPlugin;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    storage_buffer_sized, texture_storage_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderGraph, RenderQueue};
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderPlugin, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;
use bevy::window::ExitCondition;
use bevy_prism::prelude::*;
use prism_bevy_compat::render::wgpu_extra::{
    ComputePassTimestampWrites, QuerySet, QuerySetDescriptor, QueryType,
};

const N: u32 = 100_000;
const SIZE: u32 = 1024;
const GRID_LEN: u64 = 64 * 64 * 5;
const DT: f32 = 1.0 / 60.0;
const FRAMES: usize = 3000;
const WARMUP: usize = 500;

// ---------------------------------------------------------------------------
// Orchestration
// ---------------------------------------------------------------------------

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some(mode @ ("raw" | "prism" | "empty" | "idle" | "nocompute")) => {
            run(mode.to_string().leak())
        }
        Some(other) => {
            eprintln!("unknown mode `{other}` (raw | prism | empty | idle | nocompute)")
        }
        None => orchestrate(),
    }
}

/// Runs each mode in its own process (3 interleaved runs; GPU in a separate run) and prints the
/// medians.
fn orchestrate() {
    let exe = std::env::current_exe().expect("current_exe");
    let child = |mode: &str, gpu: bool| -> Option<Vec<f64>> {
        let out = std::process::Command::new(&exe)
            .arg(mode)
            .env("PRISM_BENCH_GPU", if gpu { "1" } else { "0" })
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().find(|l| l.starts_with("RESULT "))?;
        Some(line.split_whitespace().skip(2).filter_map(|v| v.parse().ok()).collect())
    };
    let modes = ["empty", "raw", "nocompute", "idle", "prism"];
    let rounds: usize =
        std::env::var("PRISM_BENCH_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let mut cpu: Vec<Vec<Vec<f64>>> = vec![Vec::new(); modes.len()];
    for round in 0..rounds {
        for (i, m) in modes.iter().enumerate() {
            match child(m, false) {
                Some(v) => {
                    println!("run {round} {m:>5}: {v:.3?}");
                    cpu[i].push(v);
                }
                None => println!("run {round} {m:>5}: failed"),
            }
        }
    }
    let median = |rows: &[Vec<f64>], k: usize| {
        let mut v: Vec<f64> = rows.iter().filter_map(|r| r.get(k).copied()).collect();
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
    };
    println!("\nCPU (ms, medians of {rounds} runs; {FRAMES} frames, minus the first {WARMUP})");
    println!("| mode | frame mean | frame p50 | Render mean | Render p50 |");
    println!("|---|---|---|---|---|");
    for (i, m) in modes.iter().enumerate() {
        println!(
            "| {m} | {:.3} | {:.3} | {:.3} | {:.3} |",
            median(&cpu[i], 0),
            median(&cpu[i], 1),
            median(&cpu[i], 2),
            median(&cpu[i], 3)
        );
    }
    let (e, r, p) = (median(&cpu[0], 1), median(&cpu[1], 1), median(&cpu[4], 1));
    let (nc, idle) = (median(&cpu[2], 1), median(&cpu[3], 1));
    println!(
        "\ncompute cost with no jobs (idle − nocompute, p50): {:+.3} ms; Prism plugins with no jobs (idle − empty): {:+.3} ms",
        idle - nc,
        idle - e
    );
    println!(
        "\nvs raw: frame p50 +{:.3} ms ({:+.1}%); compute only (frame − empty): raw {:.3} ms, prism {:.3} ms",
        p - r,
        (p - r) / r * 100.0,
        r - e,
        p - e
    );
    println!("\nGPU (ms, mean of the measured frames)");
    for m in ["raw", "prism"] {
        match child(m, true) {
            Some(v) => println!("| {m} | {:.4} | ({} samples) |", v[4], v[5]),
            None => println!("| {m} | failed | |"),
        }
    }
}

/// Collected times (main and render world).
#[derive(Default)]
struct Samples {
    frame_ms: Vec<f64>,
    render_ms: Vec<f64>,
    gpu_ms: Vec<f64>,
}

static SAMPLES: Mutex<Samples> =
    Mutex::new(Samples { frame_ms: Vec::new(), render_ms: Vec::new(), gpu_ms: Vec::new() });

fn run(mode: &'static str) {
    let gpu = std::env::var("PRISM_BENCH_GPU").is_ok_and(|v| v == "1");
    let mut app = App::new();
    app.add_plugins(MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::ZERO)));
    if mode == "idle" {
        app.add_plugins(PrismHeadlessPlugin);
    } else if mode == "nocompute" {
        app.add_plugins((
            WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            },
            AssetPlugin::default(),
            ImagePlugin::default(),
            MeshPlugin,
            CameraPlugin,
            RenderPlugin::default(),
            CorePipelinePlugin,
            prism_shader::PrismShaderPlugin,
            prism_gpu::PrismGpuPlugin,
        ));
    } else if mode == "prism" {
        app.add_plugins(PrismHeadlessPlugin)
            .add_kernel::<Boids>()
            .add_systems(Startup, prism_setup);
        if gpu {
            // GPU time from Prism's own timings (sum of the frame's nodes).
            app.insert_resource(PrismTimingSettings { enabled: true, diagnostics: false })
                .add_systems(Last, |t: Res<PrismTimings>, mut last: Local<u64>| {
                    if t.frames != *last && !t.nodes.is_empty() {
                        *last = t.frames;
                        SAMPLES.lock().unwrap().gpu_ms.push(t.total_ms());
                    }
                });
        }
    } else {
        // The same plugins as `PrismHeadlessPlugin`, without Prism's.
        app.add_plugins((
            WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            },
            AssetPlugin::default(),
            ImagePlugin::default(),
            MeshPlugin,
            CameraPlugin,
            RenderPlugin::default(),
            CorePipelinePlugin,
        ));
        if mode == "raw" {
            app.add_plugins(RawBoidsPlugin);
        }
    }
    // Run as a binary without the assets folder, the `prism` mode would measure frames with no
    // dispatch.
    if let Some(e) = bevy_prism::example::asset_root_error(&app) {
        eprintln!("ERROR (prism): {e}");
        std::process::exit(1);
    }
    let frames: usize =
        std::env::var("PRISM_BENCH_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(FRAMES);
    app.add_systems(
        Last,
        move |time: Res<Time<Real>>, mut exit: MessageWriter<AppExit>, mut n: Local<usize>| {
            *n += 1;
            let mut s = SAMPLES.lock().unwrap();
            if *n > WARMUP {
                s.frame_ms.push(time.delta_secs_f64() * 1000.0);
            }
            if *n >= frames {
                let stat = |v: &mut Vec<f64>| {
                    if v.is_empty() {
                        return (f64::NAN, f64::NAN);
                    }
                    let mean = v.iter().sum::<f64>() / v.len() as f64;
                    v.sort_by(f64::total_cmp);
                    (mean, v[v.len() / 2])
                };
                let Samples { frame_ms, render_ms, gpu_ms } = &mut *s;
                let (fm, fp) = stat(frame_ms);
                let (rm, rp) = stat(render_ms);
                let (gm, _) = stat(gpu_ms);
                println!("RESULT {mode} {fm:.4} {fp:.4} {rm:.4} {rp:.4} {gm:.4} {}", gpu_ms.len());
                exit.write(AppExit::Success);
            }
        },
    );
    if std::env::var_os("PRISM_BENCH_SYSTEMS").is_some() {
        app.add_systems(Last, count_systems);
    }
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        if std::env::var_os("PRISM_BENCH_SYSTEMS").is_some() {
            render_app.add_systems(Render, count_systems.in_set(RenderSystems::Cleanup));
        }
        render_app
            .add_systems(Render, render_start.in_set(RenderSystems::ExtractCommands))
            .add_systems(Render, render_end.in_set(RenderSystems::Cleanup));
        if gpu && mode == "raw" {
            render_app
                .add_systems(RenderStartup, init_stopwatch)
                .add_systems(Render, stopwatch_map.in_set(RenderSystems::Cleanup));
        }
    }
    app.run();
}

/// Number of systems per schedule (once, on frame 10): Prism's fixed cost is mostly Bevy's
/// per-system executor cost.
fn count_systems(world: &mut World) {
    let frame = world.resource::<bevy::diagnostic::FrameCount>().0;
    if frame != 10 {
        return;
    }
    let mut total = 0;
    let mut parts = Vec::new();
    for (label, schedule) in world.resource::<Schedules>().iter() {
        let n = schedule.systems_len();
        total += n;
        if n > 0 {
            parts.push(format!("{label:?}={n}"));
        }
    }
    parts.sort();
    println!("SYSTEMS total={total} {}", parts.join(" "));
}

/// Duration of the `Render` schedule (render world, includes the `RenderGraph` with the
/// dispatches).
#[derive(Resource)]
struct RenderStart(Instant);

fn render_start(mut commands: Commands) {
    commands.insert_resource(RenderStart(Instant::now()));
}

fn render_end(start: Option<Res<RenderStart>>, frames: Res<bevy::diagnostic::FrameCount>) {
    if let Some(s) = start
        && frames.0 as usize > WARMUP
    {
        SAMPLES.lock().unwrap().render_ms.push(s.0.elapsed().as_secs_f64() * 1000.0);
    }
}

// ---------------------------------------------------------------------------
// `prism` mode
// ---------------------------------------------------------------------------

#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy)]
struct Boid {
    pos: Vec2,
    vel: Vec2,
}

#[derive(GpuType, Clone, Copy, PartialEq, Eq)]
#[gpu(module = "boids::types")]
#[repr(u32)]
enum Pass {
    Seed,
    Clear,
    Bin,
    Simulate,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl")]
struct Boids {
    #[storage(read_write)]
    boids: GpuBuffer<Boid>,
    #[storage(read_write, atomic)]
    grid: GpuBuffer<i32>,
    #[storage_texture(write, format = "rgba8unorm")]
    image: GpuTexture,
    #[storage(read_write, atomic)]
    inside: GpuBuffer<u32>,
    #[uniform]
    dt: f32,
    #[variant]
    pass: Pass,
}

fn prism_setup(mut commands: Commands, mut gpu: GpuAssets) {
    let image = gpu.storage_texture_2d((SIZE, SIZE), TextureFormat::Rgba8Unorm);
    let boids = gpu.buffer_uninit::<Boid>(N as u64);
    let k = Boids {
        boids: boids.clone(),
        grid: gpu.buffer_uninit(GRID_LEN),
        image: image.clone(),
        inside: gpu.counter(),
        dt: DT,
        pass: Pass::Seed,
    };
    commands.spawn((k.clone(), Dispatch::per_element(&boids), RunOnce, GpuLabel::new("seed")));
    commands.spawn((
        Boids { pass: Pass::Clear, ..k.clone() },
        Dispatch::per_pixel(&image),
        GpuLabel::new("clear"),
    ));
    commands.spawn((
        Boids { pass: Pass::Bin, ..k.clone() },
        Dispatch::per_element(&boids),
        GpuLabel::new("bin"),
    ));
    commands.spawn((
        Boids { pass: Pass::Simulate, ..k },
        Dispatch::per_element(&boids),
        GpuLabel::new("simulate"),
    ));
}

// ---------------------------------------------------------------------------
// `raw` mode: the same workload written by hand
// ---------------------------------------------------------------------------

const RAW_SHADER: Handle<Shader> = uuid_handle!("2f5d8c3a-7e41-4b9a-a6d2-90c1e3f4b5a7");

/// `boids.wesl` with the declarations Prism generates written by hand.
fn raw_shader_source() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/shaders/boids.wesl");
    let src = std::fs::read_to_string(path).expect("assets/shaders/boids.wesl");
    let decls = "struct Boid { pos: vec2<f32>, vel: vec2<f32> }\n\
        @group(0) @binding(0) var<storage, read_write> boids: array<Boid>;\n\
        @group(0) @binding(1) var<storage, read_write> grid: array<atomic<i32>>;\n\
        @group(0) @binding(2) var image: texture_storage_2d<rgba8unorm, write>;\n\
        @group(0) @binding(3) var<storage, read_write> inside: array<atomic<u32>>;\n\
        @group(0) @binding(4) var<uniform> dt: f32;\n";
    src.lines()
        .map(|l| {
            if l.starts_with("import prism_generated") {
                decls
            } else if l.starts_with("import boids") {
                ""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
struct RawHandles {
    boids: Handle<ShaderBuffer>,
    grid: Handle<ShaderBuffer>,
    inside: Handle<ShaderBuffer>,
    image: Handle<Image>,
}

struct RawBoidsPlugin;

impl Plugin for RawBoidsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractResourcePlugin::<RawHandles>::default())
            .add_systems(Startup, raw_setup);
        let render_app = app.sub_app_mut(RenderApp);
        render_app
            .add_systems(RenderStartup, init_raw_pipelines)
            .add_systems(Render, prepare_raw_bind_group.in_set(RenderSystems::PrepareBindGroups))
            .add_systems(RenderGraph, raw_dispatch.before(camera_driver));
    }
}

fn raw_setup(
    mut commands: Commands,
    mut shaders: ResMut<Assets<Shader>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut images: ResMut<Assets<Image>>,
) {
    let _ = shaders
        .insert(RAW_SHADER.id(), Shader::from_wesl(raw_shader_source(), "bench/boids_raw.wesl"));
    let buffer = |len: u64, buffers: &mut Assets<ShaderBuffer>| {
        buffers.add(ShaderBuffer::with_size(len, RenderAssetUsages::RENDER_WORLD))
    };
    let size = Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    commands.insert_resource(RawHandles {
        boids: buffer(u64::from(N) * 16, &mut buffers),
        grid: buffer(GRID_LEN * 4, &mut buffers),
        inside: buffer(16, &mut buffers),
        image: images.add(image),
    });
}

#[derive(Resource)]
struct RawPipelines {
    layout: BindGroupLayoutDescriptor,
    /// Seed, Clear, Bin, Simulate.
    passes: [CachedComputePipelineId; 4],
    dt: Buffer,
}

fn init_raw_pipelines(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "raw_boids_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer_sized(false, None),
                storage_buffer_sized(false, None),
                texture_storage_2d(TextureFormat::Rgba8Unorm, StorageTextureAccess::WriteOnly),
                storage_buffer_sized(false, None),
                uniform_buffer_sized(false, NonZeroU64::new(4)),
            ),
        ),
    );
    let passes = ["PASS_SEED", "PASS_CLEAR", "PASS_BIN", "PASS_SIMULATE"].map(|def| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(Cow::Owned(format!("raw_boids_{def}"))),
            layout: vec![layout.clone()],
            shader: RAW_SHADER,
            shader_defs: vec![ShaderDefVal::Bool(def.into(), true)],
            entry_point: Some(Cow::Borrowed("main")),
            ..default()
        })
    });
    let dt = device.create_buffer(&BufferDescriptor {
        label: Some("raw_boids_dt"),
        size: 16,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    commands.insert_resource(RawPipelines { layout, passes, dt });
}

/// Cached bind group (rebuilt only if the buffers/texture change) and the frame's uniform.
#[derive(Resource)]
struct RawBindGroup {
    key: [BufferId; 3],
    group: BindGroup,
}

#[allow(clippy::too_many_arguments)]
fn prepare_raw_bind_group(
    mut commands: Commands,
    pipelines: Res<RawPipelines>,
    handles: Option<Res<RawHandles>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    cache: Res<PipelineCache>,
    queue: Res<RenderQueue>,
    current: Option<Res<RawBindGroup>>,
) {
    let Some(h) = handles else { return };
    let (Some(b), Some(g), Some(i), Some(img)) =
        (buffers.get(&h.boids), buffers.get(&h.grid), buffers.get(&h.inside), images.get(&h.image))
    else {
        return;
    };
    queue.write_buffer(&pipelines.dt, 0, &DT.to_le_bytes());
    let key = [b.buffer.id(), g.buffer.id(), i.buffer.id()];
    if current.is_some_and(|c| c.key == key) {
        return;
    }
    let group = device.create_bind_group(
        Some("raw_boids_bind_group"),
        &cache.get_bind_group_layout(&pipelines.layout),
        &BindGroupEntries::sequential((
            b.buffer.as_entire_binding(),
            g.buffer.as_entire_binding(),
            &img.texture_view,
            i.buffer.as_entire_binding(),
            pipelines.dt.as_entire_binding(),
        )),
    );
    commands.insert_resource(RawBindGroup { key, group });
}

fn raw_dispatch(
    mut ctx: RenderContext,
    pipelines: Option<Res<RawPipelines>>,
    group: Option<Res<RawBindGroup>>,
    cache: Res<PipelineCache>,
    mut stopwatch: Option<ResMut<Stopwatch>>,
    mut seeded: Local<bool>,
) {
    let (Some(p), Some(group)) = (pipelines, group) else { return };
    let Some(ps) =
        p.passes.iter().map(|id| cache.get_compute_pipeline(*id)).collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let encoder = ctx.command_encoder();
    if let Some(sw) = stopwatch.as_deref_mut() {
        sw.collect();
    }
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("raw_boids"),
            timestamp_writes: stopwatch.as_deref().map(Stopwatch::writes),
        });
        pass.set_bind_group(0, &group.group, &[]);
        let per_boid = N.div_ceil(64);
        if !*seeded {
            *seeded = true;
            pass.set_pipeline(ps[0]);
            pass.dispatch_workgroups(per_boid, 1, 1);
        }
        pass.set_pipeline(ps[1]);
        pass.dispatch_workgroups(SIZE / 64, SIZE, 1); // per_pixel with a 64×1 workgroup
        pass.set_pipeline(ps[2]);
        pass.dispatch_workgroups(per_boid, 1, 1);
        pass.set_pipeline(ps[3]);
        pass.dispatch_workgroups(per_boid, 1, 1);
    }
    if let Some(sw) = stopwatch.as_deref_mut() {
        sw.finish(encoder);
    }
}

// ---------------------------------------------------------------------------
// GPU stopwatch for the `raw` mode (`prism` uses `PrismTimings`)
// ---------------------------------------------------------------------------

const SW_IDLE: u8 = 0;
const SW_COPIED: u8 = 1;
const SW_MAPPING: u8 = 2;
const SW_MAPPED: u8 = 3;

/// Timestamps at the start/end of the `raw` mode's compute pass, resolved and read back.
#[derive(Resource)]
struct Stopwatch {
    queries: QuerySet,
    resolve: Buffer,
    staging: Buffer,
    state: Arc<AtomicU8>,
    period_ns: f64,
}

fn init_stopwatch(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    if !device.features().contains(WgpuFeatures::TIMESTAMP_QUERY) {
        eprintln!("no TIMESTAMP_QUERY: no GPU time");
        return;
    }
    let buffer = |usage, label| {
        device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: 16,
            usage,
            mapped_at_creation: false,
        })
    };
    commands.insert_resource(Stopwatch {
        queries: device.wgpu_device().create_query_set(&QuerySetDescriptor {
            label: Some("bench_stopwatch"),
            ty: QueryType::Timestamp,
            count: 2,
        }),
        resolve: buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC, "bench_resolve"),
        staging: buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST, "bench_staging"),
        state: Arc::new(AtomicU8::new(SW_IDLE)),
        period_ns: f64::from(queue.get_timestamp_period()),
    });
}

impl Stopwatch {
    /// Timestamps at the start and end of the workload's compute pass.
    fn writes(&self) -> ComputePassTimestampWrites<'_> {
        ComputePassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        }
    }

    /// Reads the previous measurement, if the staging buffer has already been mapped.
    fn collect(&mut self) {
        if self.state.load(Ordering::Acquire) != SW_MAPPED {
            return;
        }
        let t = self.staging.slice(..).get_mapped_range().ok().map(|data| {
            let ts =
                |i: usize| u64::from_le_bytes(data[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8]));
            ts(1).saturating_sub(ts(0)) as f64 * self.period_ns / 1e6
        });
        self.staging.unmap();
        self.state.store(SW_IDLE, Ordering::Release);
        if let Some(t) = t {
            SAMPLES.lock().unwrap().gpu_ms.push(t);
        }
    }

    /// If the staging buffer is free, resolves the timestamps and copies them into it.
    fn finish(&mut self, encoder: &mut CommandEncoder) {
        if self.state.load(Ordering::Acquire) == SW_IDLE {
            encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
            encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.staging, 0, Some(16));
            self.state.store(SW_COPIED, Ordering::Release);
        }
    }
}

/// After submit: requests mapping of the staging buffer copied this frame.
fn stopwatch_map(sw: Option<Res<Stopwatch>>, device: Res<RenderDevice>) {
    let Some(sw) = sw else { return };
    if sw.state.load(Ordering::Acquire) == SW_COPIED {
        sw.state.store(SW_MAPPING, Ordering::Release);
        let state = sw.state.clone();
        sw.staging.slice(..).map_async(MapMode::Read, move |r| {
            state.store(if r.is_ok() { SW_MAPPED } else { SW_IDLE }, Ordering::Release);
        });
    }
    let _ = device.poll(PollType::Poll);
}
