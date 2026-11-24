//! Spike F — `RenderErrorHandler` + `RenderErrorPolicy::Recover` com recursos customizados.
//!
//! Uso: `spike_f_recovery <trigger> <bindgroups>`
//!   trigger    = `destroy`    → `wgpu::Device::destroy()` no frame 60 (DeviceLost real)
//!              | `validation` → dispatch inválido no frame 60 (ErrorType::Validation)
//!   bindgroups = `good`  → bind group recriado todo frame (padrão Prism)
//!              | `stale` → bind group criado uma vez fora do RenderStartup
//!                          (`run_if(not(resource_exists))`, como no exemplo gpu_readback)
//!
//! Recursos observados depois do Recover:
//!   - `gpu_only` : ShaderBuffer RENDER_WORLD, Uninitialized, escrito pelo kernel (out[i]=frame+i)
//!   - `rw_init`  : ShaderBuffer RENDER_WORLD com dados [7; 1024] (dados "tomados" do main world)
//!   - `both_init`: ShaderBuffer MAIN_WORLD|RENDER_WORLD com dados [7; 1024]
//!   - pipeline + uniform criados no RenderStartup; bind group conforme o modo.

use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::schedule::camera_driver,
    diagnostic::FrameCount,
    prelude::*,
    render::{
        Render, RenderApp, RenderStartup, RenderSystems,
        error_handler::{RenderError, RenderErrorHandler, RenderErrorPolicy},
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        gpu_readback::{Readback, ReadbackComplete},
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{storage_buffer_sized, uniform_buffer_sized},
            *,
        },
        renderer::{RenderContext, RenderDevice, RenderGraph, RenderQueue},
        settings::{RenderCreation, WgpuSettings},
        storage::{GpuShaderBuffer, ShaderBuffer},
    },
    window::WindowResolution,
};
use std::num::NonZeroU64;
use std::sync::OnceLock;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const N: u32 = 1024;
const TRIGGER_FRAME: u32 = 60;
const END_FRAME: u32 = 240;

static STARTUP_RUNS: AtomicU32 = AtomicU32::new(0);
static HANDLER_CALLS: AtomicU32 = AtomicU32::new(0);
static LAST_DISPATCH_FRAME: AtomicU32 = AtomicU32::new(0);
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static ARGS: OnceLock<(String, String)> = OnceLock::new();

fn trigger() -> &'static str {
    &ARGS.get().unwrap().0
}
fn good() -> bool {
    ARGS.get().unwrap().1 == "good"
}

fn main() {
    let t = std::env::args().nth(1).unwrap_or_else(|| "destroy".into());
    let b = std::env::args().nth(2).unwrap_or_else(|| "good".into());
    assert!(matches!(t.as_str(), "destroy" | "validation") && matches!(b.as_str(), "good" | "stale"));
    ARGS.set((t, b)).unwrap();

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "spike_f_recovery".into(),
                    resolution: WindowResolution::new(320, 200),
                    ..default()
                }),
                ..default()
            }),
            ExtractResourcePlugin::<Bufs>::default(),
            RecoveryPlugin,
        ))
        // RenderErrorHandler é um `fn` (sem captura): (erro, main world, render world) → política.
        .insert_resource(RenderErrorHandler(handler))
        .init_resource::<Obs>()
        .add_systems(Startup, setup)
        .add_systems(Update, (watch_device, evaluate))
        .run();
}

fn handler(error: &RenderError, main_world: &mut World, _render_world: &mut World) -> RenderErrorPolicy {
    let n = HANDLER_CALLS.fetch_add(1, Relaxed) + 1;
    let frame = main_world.resource::<FrameCount>().0;
    let msg = format!("handler #{n} no frame(main) {frame}: {:?} — {}", error.ty, error.description.lines().next().unwrap_or(""));
    println!("[F] {msg}");
    if std::env::var("SPIKE_F_VERBOSE").is_ok() {
        println!("[F]   descrição completa: {}", error.description.replace('\n', " | "));
        println!("[F]   source: {:?}", error.source);
    }
    ERRORS.lock().unwrap().push(msg);
    if n == 1 {
        RenderErrorPolicy::Recover(RenderCreation::Automatic(Box::new(WgpuSettings::default())))
    } else {
        // Segundo erro: não tenta de novo; encerra e reporta.
        main_world.write_message(AppExit::error());
        RenderErrorPolicy::StopRendering
    }
}

// ---------------------------------------------------------------- main world

#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
struct Bufs {
    gpu_only: Handle<ShaderBuffer>,
    rw_init: Handle<ShaderBuffer>,
    both_init: Handle<ShaderBuffer>,
}

#[derive(Resource, Default)]
struct Obs {
    device_changes: u32,
    // (frame main na recepção, primeiros valores)
    gpu_only: Vec<(u32, [u32; 2])>,
    rw_init: Vec<(u32, [u32; 2])>,
    both_init: Vec<(u32, [u32; 2])>,
}

fn setup(mut commands: Commands, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    let gpu_only = buffers.add(ShaderBuffer::with_size(N as u64 * 4, RenderAssetUsages::RENDER_WORLD));
    let rw_init = buffers.add(ShaderBuffer::new(vec![7u32; N as usize], RenderAssetUsages::RENDER_WORLD));
    let both_init = buffers.add(ShaderBuffer::new(vec![7u32; N as usize], RenderAssetUsages::default()));

    fn obs(sel: fn(&mut Obs) -> &mut Vec<(u32, [u32; 2])>) -> impl Fn(On<ReadbackComplete>, Res<FrameCount>, ResMut<Obs>) {
        move |ev, frame, mut o| {
            let d: &[u32] = bytemuck::cast_slice(&ev.data);
            sel(&mut o).push((frame.0, [d[0], d[1]]));
        }
    }
    if std::env::args().nth(3).as_deref() != Some("noreadback") {
        commands.spawn(Readback::buffer(gpu_only.clone())).observe(obs(|o| &mut o.gpu_only));
        commands.spawn(Readback::buffer(rw_init.clone())).observe(obs(|o| &mut o.rw_init));
        commands.spawn(Readback::buffer(both_init.clone())).observe(obs(|o| &mut o.both_init));
    } else {
        println!("[F] readbacks desativados");
    }
    commands.insert_resource(Bufs { gpu_only, rw_init, both_init });
}

fn watch_device(device: Res<RenderDevice>, mut o: ResMut<Obs>, frame: Res<FrameCount>) {
    if device.is_changed() && !device.is_added() {
        o.device_changes += 1;
        println!("[F] RenderDevice do MAIN world substituído no frame {}", frame.0);
    }
}

fn evaluate(frame: Res<FrameCount>, o: Res<Obs>, mut exit: MessageWriter<AppExit>) {
    if frame.0 < END_FRAME {
        return;
    }
    let summarize = |name: &str, v: &[(u32, [u32; 2])]| {
        let before = v.iter().filter(|(f, _)| *f < TRIGGER_FRAME).last();
        let after_first = v.iter().find(|(f, _)| *f > TRIGGER_FRAME + 2);
        let after_last = v.last();
        let after_count = v.iter().filter(|(f, _)| *f > TRIGGER_FRAME + 2).count();
        println!(
            "[F] readback {name:10}: antes={before:?} | depois: {after_count} recebidos, primeiro={after_first:?}, último={after_last:?}"
        );
    };
    println!("=== spike_f_recovery trigger={} bindgroups={} ===", trigger(), if good() { "good" } else { "stale" });
    println!("[F] RenderStartup executado {} vezes", STARTUP_RUNS.load(Relaxed));
    println!("[F] RenderErrorHandler chamado {} vezes", HANDLER_CALLS.load(Relaxed));
    println!("[F] RenderDevice (main world) trocado {} vezes", o.device_changes);
    println!("[F] último frame com dispatch do kernel: {}", LAST_DISPATCH_FRAME.load(Relaxed));
    summarize("gpu_only", &o.gpu_only);
    summarize("rw_init", &o.rw_init);
    summarize("both_init", &o.both_init);
    let recovered = HANDLER_CALLS.load(Relaxed) == 1
        && STARTUP_RUNS.load(Relaxed) == 2
        && LAST_DISPATCH_FRAME.load(Relaxed) > TRIGGER_FRAME + 10;
    println!("{}", if recovered { "PASS (recuperou e o kernel voltou a produzir)" } else { "FAIL/NÃO RECUPEROU" });
    exit.write(AppExit::Success);
}

// ---------------------------------------------------------------- render world

struct RecoveryPlugin;

impl Plugin for RecoveryPlugin {
    fn build(&self, app: &mut App) {
        let shader = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .add(Shader::from_wesl(include_str!("fill.wesl"), "spike_f/fill.wesl"));
        let ra = app.sub_app_mut(RenderApp);
        ra.insert_resource(FillShader(shader))
            .add_systems(RenderStartup, init)
            .add_systems(RenderGraph, (fill, sabotage).chain().before(camera_driver))
            .add_systems(RenderGraph, (own_readback, poll_device).chain().in_set(bevy::render::renderer::RenderGraphSystems::Finish));
        if good() {
            ra.add_systems(Render, prepare_every_frame.in_set(RenderSystems::PrepareBindGroups));
        } else {
            ra.add_systems(
                Render,
                prepare_once
                    .in_set(RenderSystems::PrepareBindGroups)
                    .run_if(not(resource_exists::<FillBindGroup>)),
            );
        }
        ra.add_systems(Render, write_frame.in_set(RenderSystems::Prepare));
    }
}

#[derive(Resource)]
struct FillShader(Handle<Shader>);

/// Criado no RenderStartup (re-executado depois do Recover).
#[derive(Resource)]
struct FillPipeline {
    layout: BindGroupLayoutDescriptor,
    id: CachedComputePipelineId,
    frame_uniform: Buffer,
}

#[derive(Resource)]
struct FillBindGroup(BindGroup);

fn init(mut commands: Commands, cache: Res<PipelineCache>, shader: Res<FillShader>, device: Res<RenderDevice>, frame: Option<Res<FrameCount>>) {
    let n = STARTUP_RUNS.fetch_add(1, Relaxed) + 1;
    println!("[F] RenderStartup #{n} (frame render {:?})", frame.map(|f| f.0));
    let layout = BindGroupLayoutDescriptor::new(
        "spike_f",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (storage_buffer_sized(false, None), uniform_buffer_sized(false, NonZeroU64::new(16))),
        ),
    );
    let id = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("spike_f_fill".into()),
        layout: vec![layout.clone()],
        shader: shader.0.clone(),
        entry_point: Some("fill".into()),
        ..default()
    });
    let frame_uniform = device.create_buffer(&BufferDescriptor {
        label: Some("spike_f_frame"),
        size: 16,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    commands.insert_resource(FillPipeline { layout, id, frame_uniform });
}

fn write_frame(p: Res<FillPipeline>, queue: Res<RenderQueue>, frame: Res<FrameCount>) {
    queue.write_buffer(&p.frame_uniform, 0, bytemuck::cast_slice(&[frame.0, 0, 0, 0]));
}

fn make_bg(p: &FillPipeline, cache: &PipelineCache, device: &RenderDevice, b: &GpuShaderBuffer) -> BindGroup {
    device.create_bind_group(
        "spike_f",
        &cache.get_bind_group_layout(&p.layout),
        &BindGroupEntries::sequential((b.buffer.as_entire_binding(), p.frame_uniform.as_entire_binding())),
    )
}

fn prepare_every_frame(
    mut commands: Commands,
    p: Res<FillPipeline>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    bufs: Option<Res<Bufs>>,
    gpu: Res<RenderAssets<GpuShaderBuffer>>,
) {
    let Some(b) = bufs.and_then(|b| gpu.get(&b.gpu_only)) else { return };
    commands.insert_resource(FillBindGroup(make_bg(&p, &cache, &device, b)));
}

fn prepare_once(
    mut commands: Commands,
    p: Res<FillPipeline>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    bufs: Option<Res<Bufs>>,
    gpu: Res<RenderAssets<GpuShaderBuffer>>,
) {
    let Some(b) = bufs.and_then(|b| gpu.get(&b.gpu_only)) else { return };
    println!("[F] (stale) bind group criado uma única vez");
    commands.insert_resource(FillBindGroup(make_bg(&p, &cache, &device, b)));
}

fn fill(mut ctx: RenderContext, p: Res<FillPipeline>, cache: Res<PipelineCache>, bg: Option<Res<FillBindGroup>>, frame: Res<FrameCount>) {
    let (Some(pipeline), Some(bg)) = (cache.get_compute_pipeline(p.id), bg) else { return };
    LAST_DISPATCH_FRAME.store(frame.0, Relaxed);
    let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bg.0, &[]);
    pass.dispatch_workgroups(N.div_ceil(64), 1, 1);
}

/// Provoca o erro no frame TRIGGER_FRAME.
fn sabotage(mut ctx: RenderContext, frame: Res<FrameCount>, device: Res<RenderDevice>, p: Res<FillPipeline>, cache: Res<PipelineCache>, bg: Option<Res<FillBindGroup>>) {
    if frame.0 != TRIGGER_FRAME || STARTUP_RUNS.load(Relaxed) != 1 {
        return;
    }
    match trigger() {
        "destroy" => {
            println!("[F] frame {}: wgpu::Device::destroy()", frame.0);
            device.wgpu_device().destroy();
        }
        _ => {
            println!("[F] frame {}: dispatch_workgroups(1_000_000, 1, 1) (excede max_compute_workgroups_per_dimension)", frame.0);
            let (Some(pipeline), Some(bg)) = (cache.get_compute_pipeline(p.id), bg) else { return };
            let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bg.0, &[]);
            pass.dispatch_workgroups(1_000_000, 1, 1);
        }
    }
}

/// Readback "manual" (independente do `Readback` do Bevy): staging MAP_READ + map_async + poll(wait).
/// Roda no set Finish (depois do Submit do frame) nos frames 50 e 200.
fn own_readback(
    frame: Res<FrameCount>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    bufs: Option<Res<Bufs>>,
    gpu: Res<RenderAssets<GpuShaderBuffer>>,
) {
    if frame.0 != 50 && frame.0 != 200 {
        return;
    }
    let Some(bufs) = bufs else { return };
    for (name, h) in [("gpu_only", &bufs.gpu_only), ("rw_init", &bufs.rw_init), ("both_init", &bufs.both_init)] {
        let Some(b) = gpu.get(h) else {
            println!("[F] own_readback frame {}: {name} ausente em RenderAssets", frame.0);
            continue;
        };
        let staging = device.create_buffer(&BufferDescriptor {
            label: Some("spike_f_staging"),
            size: 8,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&CommandEncoderDescriptor::default());
        enc.copy_buffer_to_buffer(&b.buffer, 0, &staging, 0, 8);
        queue.submit([enc.finish()]);
        let slice = staging.slice(..);
        slice.map_async(MapMode::Read, |_| {});
        let _ = device.poll(PollType::wait_indefinitely());
        let v: Vec<u32> = match slice.get_mapped_range() {
            Ok(r) => bytemuck::cast_slice(&r).to_vec(),
            Err(e) => {
                println!("[F] own_readback frame {}: {name} falhou: {}", frame.0, format!("{e:?}").replace('\n', " "));
                continue;
            }
        };
        println!("[F] own_readback frame {}: {name:10} = {:?} (had_data={})", frame.0, v, b.had_data);
    }
}

/// Com SPIKE_F_POLL=1: `device.poll(PollType::Poll)` não bloqueante todo frame, para que o callback de
/// DeviceLost seja entregue logo (o Bevy não faz poll explícito por frame).
fn poll_device(device: Res<RenderDevice>) {
    if std::env::var("SPIKE_F_POLL").is_ok() {
        let _ = device.poll(PollType::Poll);
    }
}
