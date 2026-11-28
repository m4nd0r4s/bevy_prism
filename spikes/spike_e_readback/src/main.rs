//! Spike E — GPU readback in Bevy 0.20 (`bevy::render::gpu_readback`).
//!
//! A kernel writes `data[i] = frame + i` into a `ShaderBuffer` of 1M u32 (4 MiB) every frame,
//! where `frame` is the main world's `FrameCount` extracted into the render world. A `Readback::buffer`
//! reads the whole buffer every frame; the `ReadbackComplete` observer compares the frame written by
//! the GPU with the current `FrameCount` → latency in frames and in ms.
//!
//! Modes: `every` (readback every frame, default), `off` (no readback: frame time baseline),
//! `once` (`ReadbackOnce` triggered at frame 60).

use bevy::{
    asset::RenderAssetUsages,
    diagnostic::FrameCount,
    prelude::*,
    render::{
        Render, RenderApp, RenderStartup, RenderSystems,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        gpu_readback::{Readback, ReadbackComplete, ReadbackOnce},
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{storage_buffer_sized, uniform_buffer_sized},
            *,
        },
        renderer::{RenderContext, RenderDevice, RenderGraph, RenderQueue},
        storage::{GpuShaderBuffer, ShaderBuffer},
    },
    core_pipeline::schedule::camera_driver,
    window::{PresentMode, WindowResolution},
};
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

const N: u32 = 1 << 20;
const RUN_FRAMES: u32 = 400;
const WARMUP: u32 = 60;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "every".into());
    assert!(matches!(mode.as_str(), "every" | "off" | "once"));
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: format!("spike_e_readback ({mode})"),
                    resolution: WindowResolution::new(320, 200),
                    present_mode: PresentMode::AutoNoVsync,
                    ..default()
                }),
                ..default()
            }),
            ExtractResourcePlugin::<DataBuffer>::default(),
            FillPlugin,
        ))
        .insert_resource(Mode(mode))
        .init_resource::<Stats>()
        .add_systems(Startup, setup)
        .add_systems(First, stamp_frame_start)
        .add_systems(Update, (trigger_once, evaluate))
        .run();
}

#[derive(Resource)]
struct Mode(String);

#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
struct DataBuffer(Handle<ShaderBuffer>);

#[derive(Resource, Default)]
struct Stats {
    frame_start: HashMap<u32, Instant>,
    frame_lat: Vec<u32>,
    ms_lat: Vec<f64>,
    convert_us: Vec<f64>,
    bad: u32,
    received: u32,
    frame_times: Vec<f64>,
    last_frame: Option<Instant>,
    first_rx_frame: Option<u32>,
}

fn setup(mut commands: Commands, mut buffers: ResMut<Assets<ShaderBuffer>>, mode: Res<Mode>) {
    // 0.20 API: GPU-only ShaderBuffer = ShaderBufferData::Uninitialized(bytes).
    // The default usage (STORAGE|COPY_SRC|COPY_DST) already allows readback (needs COPY_SRC).
    let buf = ShaderBuffer::with_size(N as u64 * 4, RenderAssetUsages::RENDER_WORLD);
    assert!(buf.buffer_usage.contains(BufferUsages::COPY_SRC));
    let handle = buffers.add(buf);

    // Example of the 0.20 typed API (no copy): ShaderBuffer::from(Vec<T>) + cast_slice.
    let typed = ShaderBuffer::from(vec![1u32, 2, 3, 4]);
    let view: &[u32] = typed.cast_slice::<u32>().unwrap();
    println!("[api] ShaderBuffer::from(Vec<u32>).cast_slice::<u32>() = {view:?}, buffer_size={}", typed.buffer_size());

    if mode.0 == "every" {
        commands.spawn(Readback::buffer(handle.clone())).observe(on_readback);
    }
    commands.insert_resource(DataBuffer(handle));
    commands.spawn(Camera3d::default());
}

fn on_readback(ev: On<ReadbackComplete>, frame: Res<FrameCount>, mut stats: ResMut<Stats>) {
    let t0 = Instant::now();
    // The bytes already arrive in a Vec<u8> (copy made in the map_async callback).
    let data: &[u32] = bytemuck::cast_slice(&ev.data);
    let gpu_frame = data[0];
    let bad = data.iter().enumerate().any(|(i, &v)| v != gpu_frame.wrapping_add(i as u32));
    let convert = t0.elapsed().as_secs_f64() * 1e6;
    let now = frame.0;
    stats.received += 1;
    stats.bad += bad as u32;
    stats.first_rx_frame.get_or_insert(now);
    if now > WARMUP {
        stats.frame_lat.push(now - gpu_frame);
        if let Some(t) = stats.frame_start.get(&gpu_frame).copied() {
            stats.ms_lat.push(t.elapsed().as_secs_f64() * 1e3);
        }
        stats.convert_us.push(convert);
    }
}

fn trigger_once(mut commands: Commands, frame: Res<FrameCount>, mode: Res<Mode>, buf: Res<DataBuffer>) {
    if mode.0 == "once" && frame.0 == 120 {
        println!("[once] ReadbackOnce triggered at frame {}", frame.0);
        commands.spawn(ReadbackOnce::buffer(buf.0.clone())).observe(
            |ev: On<ReadbackComplete>, frame: Res<FrameCount>, mut stats: ResMut<Stats>| {
                let data: &[u32] = bytemuck::cast_slice(&ev.data);
                println!("[once] received at frame {} with data[0]={} (frame written by the GPU)", frame.0, data[0]);
                stats.received += 1;
                stats.frame_lat.push(frame.0 - data[0]);
            },
        );
    }
}

fn stamp_frame_start(frame: Res<FrameCount>, mut stats: ResMut<Stats>) {
    let now = Instant::now();
    stats.frame_start.insert(frame.0, now);
    if let Some(last) = stats.last_frame
        && frame.0 > WARMUP
    {
        stats.frame_times.push((now - last).as_secs_f64() * 1e3);
    }
    stats.last_frame = Some(now);
    let f = frame.0;
    stats.frame_start.retain(|k, _| *k + 64 > f);
}

fn evaluate(frame: Res<FrameCount>, stats: Res<Stats>, mode: Res<Mode>, mut exit: MessageWriter<AppExit>) {
    if frame.0 < RUN_FRAMES {
        return;
    }
    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let mut ft = stats.frame_times.clone();
    ft.sort_by(f64::total_cmp);
    println!("=== spike_e_readback mode={} (N = {} u32 = {} MiB) ===", mode.0, N, N * 4 / (1 << 20));
    println!(
        "[time] mean frame time {:.3} ms, median {:.3} ms ({} frames)",
        avg(&ft),
        ft.get(ft.len() / 2).copied().unwrap_or(0.0),
        ft.len()
    );
    let mut ok = true;
    match mode.0.as_str() {
        "every" => {
            let mut hist: HashMap<u32, u32> = HashMap::new();
            for l in &stats.frame_lat {
                *hist.entry(*l).or_default() += 1;
            }
            let mut h: Vec<_> = hist.into_iter().collect();
            h.sort();
            println!(
                "[received] {} readbacks in {} frames (first at frame {:?}); {} with inconsistent content",
                stats.received, frame.0, stats.first_rx_frame, stats.bad
            );
            println!("[latency] frames (FrameCount on receipt − frame written): histogram {h:?}");
            let mut ms = stats.ms_lat.clone();
            ms.sort_by(f64::total_cmp);
            println!(
                "[latency] ms since the start of the frame that produced the data: mean {:.2}, median {:.2}, p95 {:.2}",
                avg(&ms),
                ms.get(ms.len() / 2).copied().unwrap_or(0.0),
                ms.get(ms.len() * 95 / 100).copied().unwrap_or(0.0)
            );
            println!("[CPU cost] cast_slice + verification of 1M u32 in the observer: mean {:.1} µs", avg(&stats.convert_us));
            ok = stats.bad == 0 && stats.received as f64 > 0.9 * (frame.0 - stats.first_rx_frame.unwrap_or(frame.0)) as f64;
        }
        "once" => {
            ok = stats.received == 1;
            println!("[once] received: {} (expected 1); latency {:?}", stats.received, stats.frame_lat);
        }
        _ => {}
    }
    println!("{}", if ok { "PASS" } else { "FAIL" });
    let _ = Duration::ZERO;
    exit.write(if ok { AppExit::Success } else { AppExit::error() });
}

// ---------------------------------------------------------------- render world

struct FillPlugin;

impl Plugin for FillPlugin {
    fn build(&self, app: &mut App) {
        let shader = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .add(Shader::from_wesl(include_str!("fill.wesl"), "spike_e/fill.wesl"));
        app.sub_app_mut(RenderApp)
            .insert_resource(FillShader(shader))
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
            .add_systems(RenderGraph, fill.before(camera_driver));
    }
}

#[derive(Resource)]
struct FillShader(Handle<Shader>);

#[derive(Resource)]
struct FillPipeline {
    layout: BindGroupLayoutDescriptor,
    id: CachedComputePipelineId,
    /// Buffer created directly with RenderDevice (not a RenderAsset).
    frame_uniform: Buffer,
}

#[derive(Resource)]
struct FillBindGroup(BindGroup);

fn init(mut commands: Commands, cache: Res<PipelineCache>, shader: Res<FillShader>, device: Res<RenderDevice>) {
    let layout = BindGroupLayoutDescriptor::new(
        "spike_e_fill",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (storage_buffer_sized(false, None), uniform_buffer_sized(false, NonZeroU64::new(16))),
        ),
    );
    let id = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("spike_e_fill".into()),
        layout: vec![layout.clone()],
        shader: shader.0.clone(),
        entry_point: Some("fill".into()),
        ..default()
    });
    let frame_uniform = device.create_buffer(&BufferDescriptor {
        label: Some("spike_e_frame"),
        size: 16,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    commands.insert_resource(FillPipeline { layout, id, frame_uniform });
}

fn prepare(
    mut commands: Commands,
    p: Res<FillPipeline>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    frame: Res<FrameCount>,
    buf: Option<Res<DataBuffer>>,
    gpu: Res<RenderAssets<GpuShaderBuffer>>,
) {
    queue.write_buffer(&p.frame_uniform, 0, bytemuck::cast_slice(&[frame.0, 0, 0, 0]));
    let Some(b) = buf.and_then(|b| gpu.get(&b.0)) else { return };
    let bg = device.create_bind_group(
        "spike_e_fill",
        &cache.get_bind_group_layout(&p.layout),
        &BindGroupEntries::sequential((b.buffer.as_entire_binding(), p.frame_uniform.as_entire_binding())),
    );
    commands.insert_resource(FillBindGroup(bg));
}

fn fill(mut ctx: RenderContext, p: Res<FillPipeline>, cache: Res<PipelineCache>, bg: Option<Res<FillBindGroup>>) {
    let (Some(pipeline), Some(bg)) = (cache.get_compute_pipeline(p.id), bg) else { return };
    let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bg.0, &[]);
    pass.dispatch_workgroups(N.div_ceil(256), 1, 1);
}
