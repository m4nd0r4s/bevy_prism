//! Spike B — compute executor as Bevy 0.20 render systems.
//!
//! Modes (1st argument):
//!   main    → FrameStart (RenderGraph, before camera_driver) with A→B, per-view in Core3d
//!             (between Prepass and MainPass, 2 cameras) and FrameEnd (after camera_driver).
//!   weak    → main + pairs of systems with NO ECS conflict, ordered with `before_weak`.
//!   strong  → main + the same pairs ordered with `before` (strong).
//!   none    → main + the same pairs with no ordering at all.
//!
//! The REAL order on the GPU is measured with a `trace` buffer (atomic counter + STAGE per ticket)
//! read back with `bevy::render::gpu_readback::Readback`.

use bevy::{
    asset::RenderAssetUsages,
    camera::Viewport,
    core_pipeline::{
        Core3dSystems,
        schedule::{Core3d, camera_driver},
    },
    prelude::*,
    render::{
        Render, RenderApp, RenderStartup, RenderSystems,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        gpu_readback::{Readback, ReadbackComplete},
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{storage_buffer_sized, uniform_buffer},
            *,
        },
        renderer::{RenderContext, RenderDevice, RenderGraph, RenderGraphSystems, ViewQuery},
        storage::{GpuShaderBuffer, ShaderBuffer},
        view::{ViewUniform, ViewUniformOffset, ViewUniforms},
    },
    window::WindowResolution,
};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use bevy::{app::SubApp, ecs::schedule::ScheduleConfigs, ecs::system::ScheduleSystem};

const N: u32 = 4096;
const TRACE_LEN: u32 = 64;

// STAGE ids written to the trace
const S_START: u32 = 1;
const S_A: u32 = 2;
const S_B: u32 = 3;
const S_END: u32 = 9;
const S_RG_X: u32 = 50; // pair in RenderGraph (X must come before Y)
const S_RG_Y: u32 = 51;
const S_C3_P: u32 = 60; // pair in Core3d (P must come before Q)
const S_C3_Q: u32 = 61;
const STAGES: [u32; 8] = [S_START, S_A, S_B, S_END, S_RG_X, S_RG_Y, S_C3_P, S_C3_Q];

static PER_VIEW_CALLS: AtomicU32 = AtomicU32::new(0);
static MODE: OnceLock<String> = OnceLock::new();

fn mode() -> &'static str {
    MODE.get().map(|s| s.as_str()).unwrap_or("main")
}

fn main() {
    let m = std::env::args().nth(1).unwrap_or_else(|| "main".into());
    assert!(matches!(m.as_str(), "main" | "weak" | "strong" | "none"), "invalid mode: {m}");
    MODE.set(m).unwrap();

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: format!("spike_b_executor ({})", mode()),
                    resolution: WindowResolution::new(800, 400),
                    ..default()
                }),
                ..default()
            }),
            ExtractResourcePlugin::<SpikeBuffers>::default(),
            ExecutorPlugin,
        ))
        .init_resource::<Results>()
        .add_systems(Startup, setup)
        .add_systems(Update, evaluate)
        .run();
}

// ---------------------------------------------------------------- main world

#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
struct SpikeBuffers {
    a: Handle<ShaderBuffer>,
    b: Handle<ShaderBuffer>,
    trace: Handle<ShaderBuffer>,
}

#[derive(Resource, Default)]
struct Results {
    b: Option<Vec<u32>>,
    traces: Vec<Vec<u32>>,
}

fn setup(mut commands: Commands, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    // GPU-only buffers (ShaderBufferData::Uninitialized). The default usage already includes COPY_SRC|COPY_DST|STORAGE.
    let a = buffers.add(ShaderBuffer::with_size(N as u64 * 4, RenderAssetUsages::RENDER_WORLD));
    let b = buffers.add(ShaderBuffer::with_size(N as u64 * 4, RenderAssetUsages::RENDER_WORLD));
    let trace = buffers.add(ShaderBuffer::with_size(TRACE_LEN as u64 * 4, RenderAssetUsages::RENDER_WORLD));

    commands.spawn(Readback::buffer(b.clone())).observe(
        |ev: On<ReadbackComplete>, mut r: ResMut<Results>| {
            r.b = Some(bytemuck_u32(&ev.data));
        },
    );
    commands.spawn(Readback::buffer(trace.clone())).observe(
        |ev: On<ReadbackComplete>, mut r: ResMut<Results>| {
            let raw = bytemuck_u32(&ev.data);
            let n = raw[0] as usize;
            if n > 0 {
                r.traces.push(raw[1..=n.min(TRACE_LEN as usize - 1)].to_vec());
            }
        },
    );
    commands.insert_resource(SpikeBuffers { a, b, trace });

    // Two 3D cameras with viewports of different widths (320 and 400 physical px).
    for (order, x, w) in [(0isize, 0u32, 320u32), (1, 360, 400)] {
        commands.spawn((
            Camera3d::default(),
            Camera {
                order,
                viewport: Some(Viewport {
                    physical_position: UVec2::new(x, 0),
                    physical_size: UVec2::new(w, 200),
                    ..default()
                }),
                ..default()
            },
            Transform::from_xyz(0.0, 0.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
    }
}

fn bytemuck_u32(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

fn stage_name(s: u32) -> String {
    match s {
        S_START => "START".into(),
        S_A => "A".into(),
        S_B => "B".into(),
        S_END => "END".into(),
        S_RG_X => "rgX".into(),
        S_RG_Y => "rgY".into(),
        S_C3_P => "c3P".into(),
        S_C3_Q => "c3Q".into(),
        v if v >= 1000 => format!("VIEW(w={})", v - 1000),
        v => format!("?{v}"),
    }
}

fn evaluate(
    mut frame: Local<u32>,
    results: Res<Results>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if *frame < 120 {
        return;
    }
    let mut ok = true;
    println!("=== spike_b_executor mode={} ===", mode());

    // Q1: A→B
    match &results.b {
        Some(b) => {
            let bad = (0..N as usize).filter(|&i| b[i] != 2 * i as u32 + 1).count();
            println!("[Q1] b[i] == 2i+1 for {} of {} elements (b[0..4]={:?})", N as usize - bad, N, &b[..4]);
            ok &= bad == 0;
        }
        None => {
            println!("[Q1] FAIL: no readback of b");
            ok = false;
        }
    }

    // Trace (GPU order) of the last frames
    let last: Vec<_> = results.traces.iter().rev().take(30).collect();
    if let Some(t) = last.first() {
        let names: Vec<_> = t.iter().map(|&s| stage_name(s)).collect();
        println!("[GPU trace, last frame] {}", names.join(" → "));
    }
    let calls = PER_VIEW_CALLS.load(Relaxed);
    println!("[Q2] per_view_system called {calls} times in total");

    // Per-frame checks
    let mut q1_order_ok = 0;
    let mut q2_ok = 0;
    let (mut rg_xy, mut rg_yx, mut c3_pq, mut c3_qp) = (0, 0, 0, 0);
    for t in &last {
        let pos = |s: u32| t.iter().position(|&v| v == s);
        let views: Vec<_> = t.iter().enumerate().filter(|(_, v)| **v >= 1000).collect();
        if pos(S_START) == Some(0)
            && pos(S_A) < pos(S_B)
            && pos(S_END) == Some(t.len() - 1)
        {
            q1_order_ok += 1;
        }
        if views.len() == 2 && views[0].1 != views[1].1 && views.iter().all(|(i, _)| Some(*i) > pos(S_B)) {
            q2_ok += 1;
        }
        match (pos(S_RG_X), pos(S_RG_Y)) {
            (Some(x), Some(y)) if x < y => rg_xy += 1,
            (Some(_), Some(_)) => rg_yx += 1,
            _ => {}
        }
        // in Core3d there is one occurrence of P and Q per camera
        let ps: Vec<_> = t.iter().enumerate().filter(|(_, v)| **v == S_C3_P).map(|(i, _)| i).collect();
        let qs: Vec<_> = t.iter().enumerate().filter(|(_, v)| **v == S_C3_Q).map(|(i, _)| i).collect();
        for (p, q) in ps.iter().zip(qs.iter()) {
            if p < q { c3_pq += 1 } else { c3_qp += 1 }
        }
    }
    println!("[Q1] frames with START first, A before B, END last: {q1_order_ok}/{}", last.len());
    println!("[Q2] frames with exactly 2 per-view dispatches from distinct views (after B): {q2_ok}/{}", last.len());
    ok &= !last.is_empty() && q1_order_ok == last.len() && q2_ok == last.len();

    if mode() != "main" {
        println!("[Q3] RenderGraph: X before Y in {rg_xy} frames, Y before X in {rg_yx}");
        println!("[Q3] Core3d:      P before Q in {c3_pq} views, Q before P in {c3_qp}");
        if mode() == "strong" {
            ok &= rg_yx == 0 && c3_qp == 0 && rg_xy > 0;
        }
    }
    println!("{}", if ok { "PASS" } else { "FAIL" });
    exit.write(if ok { AppExit::Success } else { AppExit::error() });
}

// ---------------------------------------------------------------- render world

struct ExecutorPlugin;

impl Plugin for ExecutorPlugin {
    fn build(&self, app: &mut App) {
        // Built-in shaders (instead of assets/), added directly to Assets<Shader>.
        let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
        let handles = ShaderHandles {
            kernels: shaders.add(Shader::from_wesl(include_str!("kernels.wesl"), "spike_b/kernels.wesl")),
            stamp: shaders.add(Shader::from_wesl(include_str!("stamp.wesl"), "spike_b/stamp.wesl")),
            per_view: shaders.add(Shader::from_wesl(include_str!("per_view.wesl"), "spike_b/per_view.wesl")),
        };

        let render_app = app.sub_app_mut(RenderApp);
        render_app
            .insert_resource(handles)
            // (1) pipelines: RenderStartup (re-run after recovery)
            .add_systems(RenderStartup, init_pipelines)
            // (2) bind groups: Render / PrepareBindGroups
            .add_systems(Render, prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups))
            // (3) executors
            .add_systems(
                RenderGraph,
                (
                    // GpuStage::FrameStart — before the cameras
                    (frame_start, kernel_a, kernel_b).chain().before(camera_driver),
                    // GpuStage::FrameEnd — after the cameras, before Submit
                    frame_end.after(camera_driver).in_set(RenderGraphSystems::Render),
                ),
            )
            .add_systems(
                Core3d,
                // GpuStage::AfterPrepass, Scope::PerView
                per_view_system
                    .after(Core3dSystems::Prepass)
                    .before(Core3dSystems::MainPass),
            );

        // Q3: pairs with no ECS conflict that touch the same buffer (trace).
        // Y is added before X so that the "natural" insertion order is Y,X.
        // Configurable insertion order (2nd argument: "yx" default or "xy"), to show that,
        // without an effective edge, the topological order is arbitrary (depends on insertion details).
        let xy_first = std::env::args().nth(2).as_deref() == Some("xy");
        let rg = |x_first: bool, app: &mut SubApp, x: ScheduleConfigs<ScheduleSystem>, y: ScheduleConfigs<ScheduleSystem>| {
            if x_first {
                app.add_systems(RenderGraph, x).add_systems(RenderGraph, y);
            } else {
                app.add_systems(RenderGraph, y).add_systems(RenderGraph, x);
            }
        };
        let c3 = |x_first: bool, app: &mut SubApp, x: ScheduleConfigs<ScheduleSystem>, y: ScheduleConfigs<ScheduleSystem>| {
            if x_first {
                app.add_systems(Core3d, x).add_systems(Core3d, y);
            } else {
                app.add_systems(Core3d, y).add_systems(Core3d, x);
            }
        };
        let rg_y_cfg = || rg_y.after(kernel_b).before(camera_driver);
        let c3_q_cfg = || c3_q.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass);
        match mode() {
            "weak" => {
                rg(xy_first, render_app, rg_x.before_weak(rg_y).after(kernel_b).before(camera_driver), rg_y_cfg());
                c3(xy_first, render_app, c3_p.before_weak(c3_q).after(Core3dSystems::Prepass).before(Core3dSystems::MainPass), c3_q_cfg());
            }
            "strong" => {
                rg(xy_first, render_app, rg_x.before(rg_y).after(kernel_b).before(camera_driver), rg_y_cfg());
                c3(xy_first, render_app, c3_p.before(c3_q).after(Core3dSystems::Prepass).before(Core3dSystems::MainPass), c3_q_cfg());
            }
            "none" => {
                rg(xy_first, render_app, rg_x.after(kernel_b).before(camera_driver), rg_y_cfg());
                c3(xy_first, render_app, c3_p.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass), c3_q_cfg());
            }
            _ => {}
        }
    }
}

#[derive(Resource)]
struct ShaderHandles {
    kernels: Handle<Shader>,
    stamp: Handle<Shader>,
    per_view: Handle<Shader>,
}

#[derive(Resource)]
struct Pipelines {
    ab_layout: BindGroupLayoutDescriptor,
    trace_layout: BindGroupLayoutDescriptor,
    view_layout: BindGroupLayoutDescriptor,
    a: CachedComputePipelineId,
    b: CachedComputePipelineId,
    per_view: CachedComputePipelineId,
    stamps: Vec<(u32, CachedComputePipelineId)>,
}

fn init_pipelines(mut commands: Commands, cache: Res<PipelineCache>, shaders: Res<ShaderHandles>) {
    let ab_layout = BindGroupLayoutDescriptor::new(
        "spike_b_ab",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (storage_buffer_sized(false, None), storage_buffer_sized(false, None)),
        ),
    );
    let trace_layout = BindGroupLayoutDescriptor::new(
        "spike_b_trace",
        &BindGroupLayoutEntries::single(ShaderStages::COMPUTE, storage_buffer_sized(false, None)),
    );
    let view_layout = BindGroupLayoutDescriptor::new(
        "spike_b_view",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (uniform_buffer::<ViewUniform>(true), storage_buffer_sized(false, None)),
        ),
    );
    let q = |layout: &BindGroupLayoutDescriptor, shader: &Handle<Shader>, entry: &'static str, constants| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(format!("spike_b_{entry}").into()),
            layout: vec![layout.clone()],
            shader: shader.clone(),
            entry_point: Some(entry.into()),
            constants,
            ..default()
        })
    };
    let stamps = STAGES
        .iter()
        .map(|&s| (s, q(&trace_layout, &shaders.stamp, "stamp", vec![("STAGE".into(), s as f64)])))
        .collect();
    commands.insert_resource(Pipelines {
        a: q(&ab_layout, &shaders.kernels, "kernel_a", vec![]),
        b: q(&ab_layout, &shaders.kernels, "kernel_b", vec![]),
        per_view: q(&view_layout, &shaders.per_view, "per_view", vec![]),
        stamps,
        ab_layout,
        trace_layout,
        view_layout,
    });
}

/// Resolved pipelines + the frame's bind groups. Only exists when EVERYTHING is ready
/// ("SkipUntilReady" policy).
#[derive(Resource)]
struct Ready {
    a: ComputePipeline,
    b: ComputePipeline,
    per_view: ComputePipeline,
    stamps: Vec<(u32, ComputePipeline)>,
    ab: BindGroup,
    trace: BindGroup,
    view: BindGroup,
    trace_buf: Buffer,
    a_buf: Buffer,
    b_buf: Buffer,
}

impl Ready {
    fn stamp(&self, stage: u32) -> &ComputePipeline {
        &self.stamps.iter().find(|(s, _)| *s == stage).unwrap().1
    }
}

fn prepare_bind_groups(
    mut commands: Commands,
    pipelines: Option<Res<Pipelines>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    buffers: Option<Res<SpikeBuffers>>,
    gpu_buffers: Res<RenderAssets<GpuShaderBuffer>>,
    view_uniforms: Res<ViewUniforms>,
) {
    commands.remove_resource::<Ready>();
    let (Some(p), Some(bufs)) = (pipelines, buffers) else { return };
    let (Some(a), Some(b), Some(t)) = (
        gpu_buffers.get(&bufs.a),
        gpu_buffers.get(&bufs.b),
        gpu_buffers.get(&bufs.trace),
    ) else {
        return;
    };
    let Some(view_binding) = view_uniforms.uniforms.binding() else { return };
    let get = |id| cache.get_compute_pipeline(id).cloned();
    let (Some(pa), Some(pb), Some(pv)) = (get(p.a), get(p.b), get(p.per_view)) else { return };
    let mut stamps = Vec::new();
    for &(s, id) in &p.stamps {
        let Some(pp) = get(id) else { return };
        stamps.push((s, pp));
    }
    let ab = device.create_bind_group(
        "spike_b_ab",
        &cache.get_bind_group_layout(&p.ab_layout),
        &BindGroupEntries::sequential((a.buffer.as_entire_binding(), b.buffer.as_entire_binding())),
    );
    let trace = device.create_bind_group(
        "spike_b_trace",
        &cache.get_bind_group_layout(&p.trace_layout),
        &BindGroupEntries::single(t.buffer.as_entire_binding()),
    );
    let view = device.create_bind_group(
        "spike_b_view",
        &cache.get_bind_group_layout(&p.view_layout),
        &BindGroupEntries::sequential((view_binding, t.buffer.as_entire_binding())),
    );
    commands.insert_resource(Ready {
        a: pa,
        b: pb,
        per_view: pv,
        stamps,
        ab,
        trace,
        view,
        trace_buf: t.buffer.clone(),
        a_buf: a.buffer.clone(),
        b_buf: b.buffer.clone(),
    });
}

fn stamp_pass(ctx: &mut RenderContext, r: &Ready, stage: u32) {
    let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor {
        label: Some("spike_b_stamp"),
        ..default()
    });
    pass.set_pipeline(r.stamp(stage));
    pass.set_bind_group(0, &r.trace, &[]);
    pass.dispatch_workgroups(1, 1, 1);
}

// --- GpuStage::FrameStart ---------------------------------------------------

fn frame_start(mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let Some(r) = r else { return };
    let enc = ctx.command_encoder();
    enc.clear_buffer(&r.trace_buf, 0, None);
    enc.clear_buffer(&r.a_buf, 0, None);
    enc.clear_buffer(&r.b_buf, 0, None);
    stamp_pass(&mut ctx, &r, S_START);
}

fn kernel_a(mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let Some(r) = r else { return };
    {
        let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor {
            label: Some("spike_b_kernel_a"),
            ..default()
        });
        pass.set_pipeline(&r.a);
        pass.set_bind_group(0, &r.ab, &[]);
        pass.dispatch_workgroups(N.div_ceil(64), 1, 1);
    }
    stamp_pass(&mut ctx, &r, S_A);
}

fn kernel_b(mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let Some(r) = r else { return };
    {
        let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor {
            label: Some("spike_b_kernel_b"),
            ..default()
        });
        pass.set_pipeline(&r.b);
        pass.set_bind_group(0, &r.ab, &[]);
        pass.dispatch_workgroups(N.div_ceil(64), 1, 1);
    }
    stamp_pass(&mut ctx, &r, S_B);
}

// --- GpuStage::FrameEnd -----------------------------------------------------

fn frame_end(mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let Some(r) = r else { return };
    stamp_pass(&mut ctx, &r, S_END);
}

// --- GpuStage::AfterPrepass, Scope::PerView ---------------------------------

fn per_view_system(view: ViewQuery<&ViewUniformOffset>, mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let Some(r) = r else { return };
    PER_VIEW_CALLS.fetch_add(1, Relaxed);
    let offset = view.into_inner();
    let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor {
        label: Some("spike_b_per_view"),
        ..default()
    });
    pass.set_pipeline(&r.per_view);
    pass.set_bind_group(0, &r.view, &[offset.offset]);
    pass.dispatch_workgroups(1, 1, 1);
}

// --- Q3: pairs that touch the same buffer, with no ECS conflict -------------

fn rg_x(mut ctx: RenderContext, r: Option<Res<Ready>>) {
    if let Some(r) = r { stamp_pass(&mut ctx, &r, S_RG_X) }
}
fn rg_y(mut ctx: RenderContext, r: Option<Res<Ready>>) {
    if let Some(r) = r { stamp_pass(&mut ctx, &r, S_RG_Y) }
}
fn c3_p(_v: ViewQuery<&ViewUniformOffset>, mut ctx: RenderContext, r: Option<Res<Ready>>) {
    if let Some(r) = r { stamp_pass(&mut ctx, &r, S_C3_P) }
}
fn c3_q(_v: ViewQuery<&ViewUniformOffset>, mut ctx: RenderContext, r: Option<Res<Ready>>) {
    if let Some(r) = r { stamp_pass(&mut ctx, &r, S_C3_Q) }
}

