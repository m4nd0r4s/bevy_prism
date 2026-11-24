//! Round-trip na GPU de vários `GpuType` (spike G sobre a API do `prism_gpu`).
//!
//! Para cada caso: `GpuAssets::buffer(Vec<T>)` → compute shader que **importa o módulo WESL
//! gerado** (`register_gpu_type`) e copia `src[i]` para `dst[i]`, escrevendo também campos
//! calculados em `extra` → readback com a API nova (`commands.readback(..).every_frame()`,
//! `CpuMirror<u32>` e `.once()`) → comparação byte a byte.
//!
//! Como ainda não existe `prism_compute`, o dispatch é feito com código de render à mão.
//! Sem adapter de GPU (ou com `PRISM_SKIP_GPU=1`) imprime `SKIP` e passa.
//!
//!   cargo test -p prism_gpu --test gpu_roundtrip

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::color::LinearRgba;
use bevy::math::*;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use prism_bevy_compat::render::binding_types::{
    storage_buffer_read_only_sized, storage_buffer_sized, uniform_buffer_sized,
};
use prism_bevy_compat::render::*;
use prism_bevy_compat::schedule::{Render, RenderApp, RenderGraph, RenderSystems, camera_driver};
use prism_gpu::prelude::*;

// ---------------------------------------------------------------------------
// Tipos
// ---------------------------------------------------------------------------

#[derive(GpuType, Clone, Copy, Debug, PartialEq)]
#[gpu(module = "rt::types")]
#[repr(C)]
pub struct PosFlags {
    pub position: Vec3,
    pub flags: u32,
}

#[gpu_type(module = "rt::boids", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Boid {
    pub position: Vec3,
    pub velocity: Vec3,
    pub flags: u32,
}

#[gpu_type(module = "rt::types", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Xform {
    pub basis: Mat3A,
    pub scale: f32,
    pub tint: LinearRgba,
}

/// Depende de `Boid`, que está noutro módulo: o módulo gerado importa-o.
#[gpu_type(module = "rt::types", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Flock {
    pub id: u32,
    pub leader: Boid,
    pub weight: f32,
    pub offset: Vec2,
}

#[gpu_type(module = "rt::types", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Arrays {
    pub ids: [u32; 3],
    pub pts: [Vec3A; 2],
    pub cells: [IVec2; 2],
    pub tail: UVec3,
}

#[gpu_type(module = "rt::types", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Mixed {
    pub a: f32,
    pub b: Vec2,
    pub c: Vec3A,
    pub d: f32,
    pub e: Mat4,
    pub f: IVec3,
    pub g: i32,
}

#[gpu_type(module = "rt::uniform", auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct Small {
    pub x: f32,
}

#[gpu_type(module = "rt::uniform", auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct UniCfg {
    pub a: f32,
    pub inner: Small,
    pub b: f32,
    pub arr: [Vec4; 2],
}

fn b(f: f32) -> u32 {
    f.to_bits()
}

// ---------------------------------------------------------------------------
// Casos
// ---------------------------------------------------------------------------

const MARKER: u32 = 0xC0FFEE;

struct CaseSpec {
    name: &'static str,
    n: usize,
    k: usize,
    expected_dst: Vec<u8>,
    expected_extra: Vec<u32>,
}

#[derive(Clone)]
struct CaseHandles {
    shader: Handle<Shader>,
    src: Handle<ShaderBuffer>,
    dst: Handle<ShaderBuffer>,
    extra: Handle<ShaderBuffer>,
    n: usize,
    uniform: bool,
}

#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
struct Cases(Vec<CaseHandles>);

#[derive(Resource, Default)]
struct Specs(Vec<CaseSpec>);

#[derive(Resource, Default)]
struct DstResults(HashMap<usize, (Vec<u8>, u32)>);

#[derive(Resource)]
struct FirstDst(GpuBuffer<Boid>);

#[derive(Component)]
struct CaseIdx(usize);

#[derive(Resource, Default)]
struct OnceState {
    requested: Option<Entity>,
    received: u32,
    data_ok: bool,
}

fn kernel_source<T: GpuType>(k: usize, extra: &[&str], uniform: bool) -> String {
    let module = T::MODULE.expect("caso sem módulo");
    let ty = T::wgsl_type();
    let (src_decl, load) = if uniform {
        (
            format!("@group(0) @binding(0) var<uniform> src: {ty};"),
            "src",
        )
    } else {
        (
            format!("@group(0) @binding(0) var<storage, read> src: array<{ty}>;"),
            "src[i]",
        )
    };
    let extra_src: String = extra
        .iter()
        .enumerate()
        .map(|(j, e)| format!("    extra[o + {j}u] = {e};\n"))
        .collect();
    format!(
        "import {module}::{ty};\n\
         {src_decl}\n\
         @group(0) @binding(1) var<storage, read_write> dst: array<{ty}>;\n\
         @group(0) @binding(2) var<storage, read_write> extra: array<u32>;\n\n\
         @compute @workgroup_size(64)\n\
         fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
         \x20   let i = id.x;\n\
         \x20   let n = arrayLength(&dst);\n\
         \x20   if (i >= n) {{ return; }}\n\
         \x20   let v = {load};\n\
         \x20   dst[i] = v;\n\
         \x20   let o = i * {k}u;\n\
         {extra_src}\
         \x20   if (i == 0u) {{ extra[n * {k}u] = {MARKER}u; }}\n\
         }}\n"
    )
}

/// Cria os buffers, o shader e os readbacks de um caso.
#[allow(clippy::too_many_arguments)]
fn add_case<T: GpuType>(
    name: &'static str,
    data: Vec<T>,
    extra: &[&str],
    expect: impl Fn(&T) -> Vec<u32>,
    uniform: bool,
    gpu: &mut GpuAssets,
    shaders: &mut Assets<Shader>,
    commands: &mut Commands,
    specs: &mut Specs,
    handles: &mut Vec<CaseHandles>,
) -> GpuBuffer<T> {
    let ci = specs.0.len();
    let k = extra.len();
    let n = data.len();
    let expected_extra = data.iter().flat_map(&expect).collect();
    let expected_dst = bytemuck::cast_slice(&data).to_vec();
    let shader = shaders.add(Shader::from_wesl(
        kernel_source::<T>(k, extra, uniform),
        format!("prism_gpu_test/case_{ci}.wesl"),
    ));
    let src_desc = GpuBufferDesc::from_data(data);
    let src = gpu.buffer_desc(if uniform {
        src_desc.add_usage(BufferUsages::UNIFORM)
    } else {
        src_desc
    });
    let dst = gpu.buffer_uninit::<T>(n as u64);
    let extra_buf = gpu.buffer_uninit::<u32>((n * k + 1) as u64);
    assert_eq!(gpu.len(&dst), Some(n as u64));
    assert!(
        gpu.read(&dst).is_none(),
        "buffer_uninit não tem cópia na CPU"
    );

    // Readback contínuo tipado de `dst`.
    commands.readback(&dst).every_frame().observe(
        move |ev: On<GpuRead<T>>, mut r: ResMut<DstResults>| {
            r.0.insert(ci, (bytemuck::cast_slice(ev.data()).to_vec(), ev.frame_age));
        },
    );
    // `extra` via CpuMirror.
    commands.spawn((CpuMirror::new(&extra_buf), CaseIdx(ci)));

    handles.push(CaseHandles {
        shader,
        src: src.handle().clone(),
        dst: dst.handle().clone(),
        extra: extra_buf.handle().clone(),
        n,
        uniform,
    });
    specs.0.push(CaseSpec {
        name,
        n,
        k,
        expected_dst,
        expected_extra,
    });
    dst
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut shaders: ResMut<Assets<Shader>>,
    mut specs: ResMut<Specs>,
) {
    let n = 8usize;
    let mut h = Vec::new();
    let (g, s, c, sp) = (&mut gpu, &mut *shaders, &mut commands, &mut *specs);

    add_case(
        "PosFlags {Vec3,u32} (derive)",
        (0..n)
            .map(|i| PosFlags {
                position: vec3(i as f32, 10.0 + i as f32, -1.5),
                flags: 0xF0 + i as u32,
            })
            .collect(),
        &["bitcast<u32>(v.position.y)", "v.flags"],
        |v| vec![b(v.position.y), v.flags],
        false,
        g,
        s,
        c,
        sp,
        &mut h,
    );

    let boids: Vec<Boid> = (0..n)
        .map(|i| {
            let f = i as f32;
            Boid::new(
                vec3(f, 1.0 + f, 2.0 + f),
                vec3(-f, -10.0 - f, 0.25 * f),
                0xB0 + i as u32,
            )
        })
        .collect();
    let boid_dst = add_case(
        "Boid {Vec3,Vec3,u32} (auto_pad)",
        boids.clone(),
        &[
            "bitcast<u32>(v.velocity.x)",
            "bitcast<u32>(v.position.y)",
            "v.flags",
        ],
        |v| vec![b(v.velocity.x), b(v.position.y), v.flags],
        false,
        g,
        s,
        c,
        sp,
        &mut h,
    );
    c.insert_resource(FirstDst(boid_dst));

    add_case(
        "Xform {Mat3A,f32,LinearRgba}",
        (0..n)
            .map(|i| {
                let f = i as f32;
                Xform::new(
                    Mat3A::from_cols(
                        vec3a(1.0, 2.0, 3.0 + f),
                        vec3a(4.0, 5.0, 6.0 + f),
                        vec3a(7.0, 8.0, 9.0 + f),
                    ),
                    0.5 + f,
                    LinearRgba::new(0.1, 0.2, 0.3 + f, 1.0),
                )
            })
            .collect(),
        &[
            "bitcast<u32>(v.basis[1][2])",
            "bitcast<u32>(v.scale)",
            "bitcast<u32>(v.tint.b)",
        ],
        |v| vec![b(v.basis.y_axis.z), b(v.scale), b(v.tint.blue)],
        false,
        g,
        s,
        c,
        sp,
        &mut h,
    );

    add_case(
        "Flock {u32,Boid,f32,Vec2} (aninhado, import)",
        boids
            .iter()
            .enumerate()
            .map(|(i, bd)| {
                Flock::new(
                    100 + i as u32,
                    *bd,
                    3.0 * i as f32,
                    vec2(0.5, -0.5 - i as f32),
                )
            })
            .collect(),
        &[
            "bitcast<u32>(v.leader.velocity.z)",
            "v.leader.flags",
            "bitcast<u32>(v.offset.y)",
            "v.id",
        ],
        |v| vec![b(v.leader.velocity.z), v.leader.flags, b(v.offset.y), v.id],
        false,
        g,
        s,
        c,
        sp,
        &mut h,
    );

    add_case(
        "Arrays {[u32;3],[Vec3A;2],[IVec2;2],UVec3}",
        (0..n)
            .map(|i| {
                let u = i as u32;
                Arrays::new(
                    [u, u + 1, u + 2],
                    [vec3a(1.0, 2.0, 3.0), vec3a(4.0, 5.0, 6.0 + i as f32)],
                    [ivec2(-1, -2), ivec2(-3 - i as i32, -4)],
                    uvec3(7, 8, 9 + u),
                )
            })
            .collect(),
        &[
            "v.ids[2]",
            "bitcast<u32>(v.pts[1].z)",
            "bitcast<u32>(v.cells[1].x)",
            "v.tail.z",
        ],
        |v| vec![v.ids[2], b(v.pts[1].z), v.cells[1].x as u32, v.tail.z],
        false,
        g,
        s,
        c,
        sp,
        &mut h,
    );

    add_case(
        "Mixed {f32,Vec2,Vec3A,f32,Mat4,IVec3,i32}",
        (0..n)
            .map(|i| {
                let f = i as f32;
                Mixed::new(
                    f,
                    vec2(1.0, 2.0),
                    vec3a(3.0, 4.0, 5.0 + f),
                    6.0 + f,
                    Mat4::from_cols_array(&core::array::from_fn(|j| j as f32 + 10.0 * f)),
                    ivec3(-7, -8 - i as i32, -9),
                    -10 - i as i32,
                )
            })
            .collect(),
        &[
            "bitcast<u32>(v.c.z)",
            "bitcast<u32>(v.d)",
            "bitcast<u32>(v.e[3][0])",
            "bitcast<u32>(v.f.y)",
            "bitcast<u32>(v.g)",
        ],
        |v| vec![b(v.c.z), b(v.d), b(v.e.w_axis.x), v.f.y as u32, v.g as u32],
        false,
        g,
        s,
        c,
        sp,
        &mut h,
    );

    add_case(
        "UniCfg {f32,Small,f32,[Vec4;2]} (uniform)",
        vec![UniCfg::new(
            1.25,
            Small::new(2.5),
            3.75,
            [vec4(1.0, 2.0, 3.0, 4.0), vec4(5.0, 6.0, 7.0, 8.0)],
        )],
        &[
            "bitcast<u32>(v.inner.x)",
            "bitcast<u32>(v.b)",
            "bitcast<u32>(v.arr[1].w)",
        ],
        |v| vec![b(v.inner.x), b(v.b), b(v.arr[1].w)],
        true,
        g,
        s,
        c,
        sp,
        &mut h,
    );

    // API de CPU: read / write_range / resize / len / counter.
    let cpu = g.buffer(vec![1u32, 2, 3, 4]);
    g.write_range(&cpu, 1, &[20, 30]);
    assert_eq!(g.read(&cpu), Some(&[1u32, 20, 30, 4][..]));
    g.resize(&cpu, 6);
    assert_eq!(g.len(&cpu), Some(6));
    assert_eq!(g.read(&cpu), Some(&[1u32, 20, 30, 4, 0, 0][..]));
    let counter = g.counter();
    assert_eq!(g.read(&counter), Some(&[0u32][..]));
    let tex = g.storage_texture_2d(uvec2(16, 16), TextureFormat::Rgba8Unorm);
    assert!(g.images().get(&*tex).is_some());

    c.insert_resource(Cases(h));
}

#[allow(clippy::too_many_arguments)]
fn check(
    mut commands: Commands,
    mirrors: Query<(&CpuMirror<u32>, &CaseIdx)>,
    dst: Res<DstResults>,
    specs: Res<Specs>,
    first_dst: Res<FirstDst>,
    mut once: ResMut<OnceState>,
    entities: Query<Entity>,
    mut frame: Local<u32>,
    mut ready_at: Local<Option<u32>>,
    device: Option<Res<RenderDevice>>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if device.is_none() && *frame > 300 {
        println!("SKIP (sem RenderDevice depois de 300 frames)");
        exit.write(AppExit::Success);
        return;
    }
    if *frame > 900 {
        println!("FAIL: timeout à espera dos readbacks");
        exit.write(AppExit::error());
        return;
    }
    let extras: HashMap<usize, &[u32]> = mirrors
        .iter()
        .filter_map(|(m, ci)| Some((ci.0, m.latest()?)))
        .collect();
    let all_marked = specs.0.iter().enumerate().all(|(ci, s)| {
        extras
            .get(&ci)
            .is_some_and(|e| e.get(s.n * s.k) == Some(&MARKER))
            && dst.0.contains_key(&ci)
    });
    if !all_marked {
        return;
    }
    let ra = *ready_at.get_or_insert(*frame);
    if *frame < ra + 3 {
        return;
    }
    // Pede um readback `.once()` depois de os dados estarem prontos.
    if once.requested.is_none() {
        let e = commands
            .readback(&first_dst.0)
            .once()
            .observe(
                |ev: On<GpuRead<Boid>>, specs: Res<Specs>, mut once: ResMut<OnceState>| {
                    once.received += 1;
                    once.data_ok =
                        bytemuck::cast_slice::<Boid, u8>(ev.data()) == specs.0[1].expected_dst;
                },
            )
            .id();
        once.requested = Some(e);
        return;
    }
    let once_entity = once.requested.expect("pedido");
    if once.received == 0 || entities.contains(once_entity) {
        return;
    }

    println!(
        "\n{:<46} {:>3} {:>10} {:>10} {:>5} {:>6}",
        "caso", "n", "dst bytes", "extra", "age", "res"
    );
    let mut all_ok = true;
    for (ci, s) in specs.0.iter().enumerate() {
        let (d, age) = &dst.0[&ci];
        let e = extras[&ci];
        let dst_ok = d[..] == s.expected_dst[..];
        let extra_ok = e[..s.n * s.k] == s.expected_extra[..];
        let ok = dst_ok && extra_ok;
        all_ok &= ok;
        println!(
            "{:<46} {:>3} {:>10} {:>10} {:>5} {:>6}",
            s.name,
            s.n,
            if dst_ok { "igual" } else { "≠" },
            if extra_ok { "igual" } else { "≠" },
            age,
            if ok { "OK" } else { "FALHA" }
        );
    }
    let once_ok = once.received == 1 && once.data_ok;
    println!(
        "readback .once(): recebido {}×, bytes iguais: {}, entidade despawnada: true",
        once.received, once.data_ok
    );
    all_ok &= once_ok;

    if all_ok {
        println!("\nPASS");
        exit.write(AppExit::Success);
    } else {
        println!("\nFAIL");
        exit.write(AppExit::error());
    }
}

// ---------------------------------------------------------------------------
// Render world (dispatch à mão; substituído pelo prism_compute no passo 4)
// ---------------------------------------------------------------------------

struct GpuCasesPlugin;

impl Plugin for GpuCasesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractResourcePlugin::<Cases>::default());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        // Regra 1/2 de recovery: ids de pipeline num recurso reiniciado no RenderStartup e bind
        // groups recriados todo frame.
        render_app
            .init_gpu_resource::<CasePipelines>()
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
            .add_systems(RenderGraph, dispatch.before(camera_driver));
    }
}

#[derive(Resource, Default)]
struct CasePipelines {
    pipelines: Vec<(BindGroupLayoutDescriptor, CachedComputePipelineId, usize)>,
    bind_groups: Vec<Option<BindGroup>>,
}

fn prepare(
    cases: Option<Res<Cases>>,
    mut pipes: ResMut<CasePipelines>,
    pipeline_cache: Res<PipelineCache>,
    render_device: Res<RenderDevice>,
    gpu_buffers: Res<RenderAssets<GpuShaderBuffer>>,
) {
    let Some(cases) = cases else { return };
    if pipes.pipelines.is_empty() {
        for c in &cases.0 {
            let entries = if c.uniform {
                BindGroupLayoutEntries::sequential(
                    ShaderStages::COMPUTE,
                    (
                        uniform_buffer_sized(false, None),
                        storage_buffer_sized(false, None),
                        storage_buffer_sized(false, None),
                    ),
                )
            } else {
                BindGroupLayoutEntries::sequential(
                    ShaderStages::COMPUTE,
                    (
                        storage_buffer_read_only_sized(false, None),
                        storage_buffer_sized(false, None),
                        storage_buffer_sized(false, None),
                    ),
                )
            };
            let layout = BindGroupLayoutDescriptor::new("prism_gpu_test", &entries);
            let id = pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some("prism_gpu_test".into()),
                layout: vec![layout.clone()],
                shader: c.shader.clone(),
                ..default()
            });
            pipes.pipelines.push((layout, id, c.n));
        }
    }
    let mut bind_groups = Vec::new();
    for (c, (layout, _, _)) in cases.0.iter().zip(pipes.pipelines.iter()) {
        let bg = match (
            gpu_buffers.get(&c.src),
            gpu_buffers.get(&c.dst),
            gpu_buffers.get(&c.extra),
        ) {
            (Some(src), Some(dst), Some(extra)) => Some(render_device.create_bind_group(
                None,
                &pipeline_cache.get_bind_group_layout(layout),
                &BindGroupEntries::sequential((
                    src.buffer.as_entire_buffer_binding(),
                    dst.buffer.as_entire_buffer_binding(),
                    extra.buffer.as_entire_buffer_binding(),
                )),
            )),
            _ => None,
        };
        bind_groups.push(bg);
    }
    pipes.bind_groups = bind_groups;
}

fn dispatch(
    mut render_context: RenderContext,
    pipeline_cache: Res<PipelineCache>,
    pipes: Res<CasePipelines>,
) {
    let mut pass = render_context
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor {
            label: Some("prism_gpu_test"),
            ..default()
        });
    for ((_, id, n), bg) in pipes.pipelines.iter().zip(&pipes.bind_groups) {
        if let CachedPipelineState::Err(e) = pipeline_cache.get_compute_pipeline_state(*id) {
            panic!("FAIL: pipeline com erro: {e}");
        }
        let (Some(pipeline), Some(bg)) = (pipeline_cache.get_compute_pipeline(*id), bg) else {
            continue;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups((*n as u32).div_ceil(64), 1, 1);
    }
}

// ---------------------------------------------------------------------------
// main (harness = false)
// ---------------------------------------------------------------------------

static RENDERER_READY: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::env::var_os("PRISM_SKIP_GPU").is_some() {
        println!("SKIP (PRISM_SKIP_GPU)");
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(run));
    match result {
        Ok(AppExit::Success) => {}
        Ok(AppExit::Error(code)) => std::process::exit(code.get().into()),
        Err(_) if !RENDERER_READY.load(Ordering::SeqCst) => {
            println!("SKIP (sem adapter de GPU)");
        }
        Err(e) => std::panic::resume_unwind(e),
    }
}

fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .disable::<WinitPlugin>(),
        ScheduleRunnerPlugin::run_loop(Duration::from_millis(2)),
        prism_shader::PrismShaderPlugin,
        PrismGpuPlugin,
        GpuCasesPlugin,
    ))
    .insert_resource(prism_shader::PrismShaderSettings { mirror_dir: None })
    .init_resource::<Specs>()
    .init_resource::<DstResults>()
    .init_resource::<OnceState>()
    .register_gpu_type::<PosFlags>()
    .register_gpu_type::<Xform>()
    .register_gpu_type::<Flock>()
    .register_gpu_type::<Arrays>()
    .register_gpu_type::<Mixed>()
    .register_gpu_type::<UniCfg>()
    .add_systems(PreStartup, || RENDERER_READY.store(true, Ordering::SeqCst))
    .add_systems(Startup, setup)
    .add_systems(Update, check);
    if app.get_sub_app(RenderApp).is_none() {
        println!("SKIP (sem RenderApp)");
        return AppExit::Success;
    }
    let rt = app.world().resource::<prism_gpu::GpuTypeModules>();
    println!(
        "==== módulo rt::types gerado ====\n{}",
        rt.source("rt::types").unwrap_or_default()
    );
    app.run()
}
