//! Spike G — round-trip na GPU de tipos `GpuType`.
//!
//! Para cada caso: `ShaderBuffer::from(Vec<T>)` → compute shader (gerado a partir do WESL
//! emitido pelo macro) copia `src[i]` para `dst[i]` e escreve valores calculados em `extra`
//! → `Readback` → comparação byte a byte na CPU.
//!
//!   cargo run -p spike_g_gputype

use std::time::Duration;

use bevy::{
    app::ScheduleRunnerPlugin,
    color::LinearRgba,
    math::*,
    platform::collections::HashMap,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        gpu_readback::{Readback, ReadbackComplete},
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{storage_buffer_read_only_sized, storage_buffer_sized, uniform_buffer_sized},
            encase, *,
        },
        renderer::{RenderContext, RenderDevice, RenderGraph},
        storage::{GpuShaderBuffer, ShaderBuffer},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use spike_g_gputype::*;

// ---------------------------------------------------------------------------
// Tipos de teste
// ---------------------------------------------------------------------------

/// 1. Layout natural (Vec3 + u32 = 16 bytes): só derive, sem auto_pad.
#[derive(GpuType, Clone, Copy, Debug, PartialEq)]
#[gpu(module = "spike::g")]
#[repr(C)]
pub struct PosFlags {
    pub position: Vec3,
    pub flags: u32,
}

/// 2. O exemplo da proposta: Vec3, Vec3, u32 → auto_pad insere 4 bytes após `position`.
#[gpu_type(module = "game::boids", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Boid {
    pub position: Vec3,
    pub velocity: Vec3,
    pub flags: u32,
}

/// 3. Matriz 3×3 (Mat3A = 3 colunas de 16 bytes = mat3x3<f32>) + LinearRgba como vec4.
#[gpu_type(module = "spike::g", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Xform {
    pub basis: Mat3A,
    pub scale: f32,
    pub tint: LinearRgba,
}

/// 4. Struct aninhado (Boid tem align 16).
#[gpu_type(module = "spike::g", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Flock {
    pub id: u32,
    pub leader: Boid,
    pub weight: f32,
    pub offset: Vec2,
}

/// 5. Arrays fixos.
#[gpu_type(module = "spike::g", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Arrays {
    pub ids: [u32; 3],
    pub pts: [Vec3A; 2],
    pub cells: [IVec2; 2],
    pub tail: UVec3,
}

/// 6. Misto: Vec3A seguido de f32 obriga `@size(16)` no WESL gerado.
#[gpu_type(module = "spike::g", auto_pad)]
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

/// 7. Regras de `uniform`: struct interno com align 4 vira @align(16) e o membro seguinte
/// fica a roundUp(16, SizeOf) de distância.
#[gpu_type(module = "spike::g", auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct Small {
    pub x: f32,
}

#[gpu_type(module = "spike::g", auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct UniCfg {
    pub a: f32,
    pub inner: Small,
    pub b: f32,
    pub arr: [Vec4; 2],
}

/// Controle negativo: o mesmo Boid "ingénuo" (repr(C) + Pod, 28 bytes) sem GpuType.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct NaiveBoid {
    position: Vec3,
    velocity: Vec3,
    flags: u32,
}

// Espelhos encase (ShaderType) p/ comparar com o caminho antigo / AsBindGroup #[uniform].
#[derive(ShaderType)]
struct BoidEncase {
    position: Vec3,
    velocity: Vec3,
    flags: u32,
}
#[derive(ShaderType)]
struct SmallEncase {
    x: f32,
}
#[derive(ShaderType)]
struct UniCfgEncaseNaive {
    a: f32,
    inner: SmallEncase,
    b: f32,
    arr: [Vec4; 2],
}
/// Com os atributos que o GpuType gera automaticamente (@align(16) @size(16)).
#[derive(ShaderType)]
struct UniCfgEncase {
    a: f32,
    #[shader(align(16))]
    #[shader(size(16))]
    inner: SmallEncase,
    b: f32,
    arr: [Vec4; 2],
}

fn b(f: f32) -> u32 {
    f.to_bits()
}

// ---------------------------------------------------------------------------
// Casos
// ---------------------------------------------------------------------------

struct CaseSpec {
    name: String,
    rust_size: usize,
    wgsl_size: usize,
    shader_src: String,
    input: Vec<u8>,
    /// bytes esperados em dst (None = controle negativo).
    expected_dst: Vec<u8>,
    expected_extra: Vec<u32>,
    n: usize,
    k: usize,
    uniform: bool,
    negative_control: bool,
}

fn shader_for<T: GpuLayout>(k: usize, extra: &str, uniform: bool) -> String {
    let ty = T::wgsl_type();
    let structs = wesl_module_of::<T>();
    let (src_decl, load) = if uniform {
        (format!("@group(0) @binding(0) var<uniform> src: {ty};"), "src".to_string())
    } else {
        (format!("@group(0) @binding(0) var<storage, read> src: array<{ty}>;"), "src[i]".to_string())
    };
    format!(
        "// ---- gerado por GpuType ----\n{structs}\n// ---- kernel do spike ----\n\
{src_decl}\n\
@group(0) @binding(1) var<storage, read_write> dst: array<{ty}>;\n\
@group(0) @binding(2) var<storage, read_write> extra: array<u32>;\n\n\
@compute @workgroup_size(64)\n\
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
    let i = id.x;\n\
    let n = arrayLength(&dst);\n\
    if (i >= n) {{ return; }}\n\
    let v = {load};\n\
    dst[i] = v;\n\
    let o = i * {k}u;\n\
{extra}\n\
    if (i == 0u) {{ extra[n * {k}u] = 0xC0FFEEu; }}\n\
}}\n"
    )
}

fn case<T: GpuLayout>(name: &str, data: Vec<T>, extra: &[&str], expect: impl Fn(&T) -> Vec<u32>) -> CaseSpec {
    let k = extra.len();
    let extra_src: String = extra.iter().enumerate().map(|(j, e)| format!("    extra[o + {j}u] = {e};\n")).collect();
    let expected_extra = data.iter().flat_map(&expect).collect();
    let input: Vec<u8> = bytemuck::cast_slice(&data).to_vec();
    CaseSpec {
        name: name.into(),
        rust_size: size_of::<T>(),
        wgsl_size: T::SIZE,
        shader_src: shader_for::<T>(k, &extra_src, false),
        expected_dst: input.clone(),
        input,
        expected_extra,
        n: data.len(),
        k,
        uniform: false,
        negative_control: false,
    }
}

fn build_cases() -> Vec<CaseSpec> {
    let n = 8usize;
    let mut cases = Vec::new();

    cases.push(case(
        "PosFlags {Vec3,u32} (derive)",
        (0..n).map(|i| PosFlags { position: vec3(i as f32, 10.0 + i as f32, -1.5), flags: 0xF0 + i as u32 }).collect(),
        &["bitcast<u32>(v.position.y)", "v.flags"],
        |v| vec![b(v.position.y), v.flags],
    ));

    let boids: Vec<Boid> = (0..n)
        .map(|i| {
            let f = i as f32;
            Boid::new(vec3(f, 1.0 + f, 2.0 + f), vec3(-f, -10.0 - f, 0.25 * f), 0xB0 + i as u32)
        })
        .collect();
    cases.push(case(
        "Boid {Vec3,Vec3,u32} (auto_pad)",
        boids.clone(),
        &["bitcast<u32>(v.velocity.x)", "bitcast<u32>(v.position.y)", "v.flags"],
        |v| vec![b(v.velocity.x), b(v.position.y), v.flags],
    ));

    cases.push(case(
        "Xform {Mat3A,f32,LinearRgba}",
        (0..n)
            .map(|i| {
                let f = i as f32;
                Xform::new(
                    Mat3A::from_cols(vec3a(1.0, 2.0, 3.0 + f), vec3a(4.0, 5.0, 6.0 + f), vec3a(7.0, 8.0, 9.0 + f)),
                    0.5 + f,
                    LinearRgba::new(0.1, 0.2, 0.3 + f, 1.0),
                )
            })
            .collect(),
        &["bitcast<u32>(v.basis[1][2])", "bitcast<u32>(v.scale)", "bitcast<u32>(v.tint.b)"],
        |v| vec![b(v.basis.y_axis.z), b(v.scale), b(v.tint.blue)],
    ));

    cases.push(case(
        "Flock {u32,Boid,f32,Vec2} (aninhado)",
        boids.iter().enumerate().map(|(i, bd)| Flock::new(100 + i as u32, *bd, 3.0 * i as f32, vec2(0.5, -0.5 - i as f32))).collect(),
        &["bitcast<u32>(v.leader.velocity.z)", "v.leader.flags", "bitcast<u32>(v.offset.y)", "v.id"],
        |v| vec![b(v.leader.velocity.z), v.leader.flags, b(v.offset.y), v.id],
    ));

    cases.push(case(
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
        &["v.ids[2]", "bitcast<u32>(v.pts[1].z)", "bitcast<u32>(v.cells[1].x)", "v.tail.z"],
        |v| vec![v.ids[2], b(v.pts[1].z), v.cells[1].x as u32, v.tail.z],
    ));

    cases.push(case(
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
        &["bitcast<u32>(v.c.z)", "bitcast<u32>(v.d)", "bitcast<u32>(v.e[3][0])", "bitcast<u32>(v.f.y)", "bitcast<u32>(v.g)"],
        |v| vec![b(v.c.z), b(v.d), b(v.e.w_axis.x), v.f.y as u32, v.g as u32],
    ));

    // Uniform: 1 elemento, var<uniform>.
    {
        let u = UniCfg::new(1.25, Small::new(2.5), 3.75, [vec4(1.0, 2.0, 3.0, 4.0), vec4(5.0, 6.0, 7.0, 8.0)]);
        let extra = ["bitcast<u32>(v.inner.x)", "bitcast<u32>(v.b)", "bitcast<u32>(v.arr[1].w)"];
        let extra_src: String = extra.iter().enumerate().map(|(j, e)| format!("    extra[o + {j}u] = {e};\n")).collect();
        let input = bytemuck::bytes_of(&u).to_vec();
        cases.push(CaseSpec {
            name: "UniCfg {f32,Small,f32,[Vec4;2]} (uniform)".into(),
            rust_size: size_of::<UniCfg>(),
            wgsl_size: <UniCfg as GpuLayout>::SIZE,
            shader_src: shader_for::<UniCfg>(extra.len(), &extra_src, true),
            expected_dst: input.clone(),
            input,
            expected_extra: vec![b(2.5), b(3.75), b(8.0)],
            n: 1,
            k: extra.len(),
            uniform: true,
            negative_control: false,
        });
    }

    // Controle negativo: bytes de NaiveBoid lidos pelo shader do Boid.
    {
        let naive: Vec<NaiveBoid> = (0..n)
            .map(|i| {
                let f = i as f32;
                NaiveBoid { position: vec3(f, 1.0 + f, 2.0 + f), velocity: vec3(-f, -10.0 - f, 0.25 * f), flags: 0xB0 + i as u32 }
            })
            .collect();
        let input: Vec<u8> = bytemuck::cast_slice(&naive).to_vec();
        let m = input.len() / size_of::<Boid>(); // 224/32 = 7
        let mut c = case(
            "CONTROLE: NaiveBoid repr(C) 28B sem GpuType",
            boids[..m].to_vec(),
            &["bitcast<u32>(v.velocity.x)", "bitcast<u32>(v.position.y)", "v.flags"],
            |v| vec![b(v.velocity.x), b(v.position.y), v.flags],
        );
        c.rust_size = size_of::<NaiveBoid>();
        c.input = input;
        c.negative_control = true;
        cases.push(c);
    }
    cases
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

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

#[derive(Resource)]
struct Specs(Vec<CaseSpec>);

#[derive(Resource, Default)]
struct Latest(HashMap<(usize, bool), Vec<u8>>);

fn main() -> AppExit {
    print_static_evidence();

    App::new()
        .add_plugins((
            DefaultPlugins
                .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                .disable::<WinitPlugin>(),
            ScheduleRunnerPlugin::run_loop(Duration::from_millis(5)),
            ExtractResourcePlugin::<Cases>::default(),
            GpuCasesPlugin,
        ))
        .init_resource::<Latest>()
        .add_systems(Startup, setup)
        .add_systems(Update, check)
        .run()
}

fn print_static_evidence() {
    println!("==== WESL gerado: Boid::wesl_module()  (module = {}) ====", Boid::WESL_MODULE);
    println!("{}", Boid::wesl_module());
    println!("==== Flock::wesl_module() ====\n{}", Flock::wesl_module());
    println!("==== Mixed::wgsl_struct() ====\n{}", Mixed::wgsl_struct());
    println!("==== Arrays::wgsl_struct() ====\n{}", Arrays::wgsl_struct());
    println!("==== Xform::wgsl_struct() ====\n{}", Xform::wgsl_struct());
    println!("==== UniCfg::wesl_module() (uniform) ====\n{}", UniCfg::wesl_module());
    println!("Boid::GPU_LAYOUT = {:?}", Boid::GPU_LAYOUT);
    println!("UniCfg::GPU_LAYOUT = {:?}", UniCfg::GPU_LAYOUT);
}

fn setup(
    mut commands: Commands,
    mut shaders: ResMut<Assets<Shader>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let specs = build_cases();
    let mut handles = Vec::new();
    for (ci, s) in specs.iter().enumerate() {
        let shader = shaders.add(Shader::from_wesl(s.shader_src.clone(), format!("spike_g/case_{ci}.wesl")));
        let mut src = ShaderBuffer::from(s.input.clone());
        if s.uniform {
            src.buffer_usage |= BufferUsages::UNIFORM;
        }
        let src = buffers.add(src);
        let dst = buffers.add(ShaderBuffer::with_size((s.n * s.wgsl_size) as u64, default()));
        let extra = buffers.add(ShaderBuffer::with_size(((s.n * s.k + 1) * 4) as u64, default()));
        for (is_extra, h) in [(false, dst.clone()), (true, extra.clone())] {
            commands.spawn(Readback::buffer(h)).observe(move |ev: On<ReadbackComplete>, mut latest: ResMut<Latest>| {
                latest.0.insert((ci, is_extra), ev.data.clone());
            });
        }
        handles.push(CaseHandles { shader, src, dst, extra, n: s.n, uniform: s.uniform });
    }
    commands.insert_resource(Cases(handles));
    commands.insert_resource(Specs(specs));
}

fn check(
    latest: Res<Latest>,
    specs: Res<Specs>,
    mut frame: Local<u32>,
    mut ready_at: Local<Option<u32>>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if *frame > 600 {
        println!("FAIL: timeout à espera dos readbacks");
        exit.write(AppExit::error());
        return;
    }
    let all_marked = specs.0.iter().enumerate().all(|(ci, s)| {
        latest.0.get(&(ci, true)).is_some_and(|d| {
            let w: &[u32] = bytemuck::cast_slice(d);
            w.get(s.n * s.k) == Some(&0xC0FFEE)
        })
    });
    if !all_marked {
        return;
    }
    let ra = *ready_at.get_or_insert(*frame);
    if *frame < ra + 3 {
        return;
    }

    println!("\n==== Round-trip GPU (ShaderBuffer::from(Vec<T>) → compute → Readback) ====");
    println!(
        "{:<46} {:>6} {:>6} {:>3} {:>10} {:>10} {:>8}",
        "caso", "rust", "wgsl", "n", "dst bytes", "extra", "res"
    );
    let mut all_ok = true;
    for (ci, s) in specs.0.iter().enumerate() {
        let dst = &latest.0[&(ci, false)];
        let extra: &[u32] = bytemuck::cast_slice(&latest.0[&(ci, true)]);
        let dst_ok = dst[..s.expected_dst.len()] == s.expected_dst[..];
        let extra_ok = extra[..s.n * s.k] == s.expected_extra[..];
        let first_bad = s.expected_dst.iter().zip(dst.iter()).position(|(a, b)| a != b);
        let ok = if s.negative_control { !dst_ok && !extra_ok } else { dst_ok && extra_ok };
        all_ok &= ok;
        println!(
            "{:<46} {:>6} {:>6} {:>3} {:>10} {:>10} {:>8}",
            s.name,
            s.rust_size,
            s.wgsl_size,
            s.n,
            if dst_ok { "igual".to_string() } else { format!("≠ @{}", first_bad.unwrap_or(0)) },
            if extra_ok { "igual" } else { "≠" },
            match (ok, s.negative_control) {
                (true, false) => "OK",
                (true, true) => "OK(≠)",
                (false, _) => "FALHA",
            }
        );
        if s.negative_control {
            for e in 1..3 {
                let g = &extra[e * 3..e * 3 + 3];
                let x = &s.expected_extra[e * 3..e * 3 + 3];
                println!(
                    "    controle elem {e}: GPU leu velocity.x={} position.y={} flags={:#x}  | esperado {} {} {:#x}",
                    f32::from_bits(g[0]), f32::from_bits(g[1]), g[2], f32::from_bits(x[0]), f32::from_bits(x[1]), x[2]
                );
            }
        }
    }

    // Item 3: encase (ShaderType, caminho de AsBindGroup #[uniform]) vs bytemuck(GpuType).
    let bd = Boid::new(vec3(1.0, 2.0, 3.0), vec3(4.0, 5.0, 6.0), 7);
    let mut sb = encase::StorageBuffer::new(Vec::<u8>::new());
    sb.write(&BoidEncase { position: bd.position, velocity: bd.velocity, flags: bd.flags }).unwrap();
    let enc = sb.into_inner();
    let boid_eq = enc == bytemuck::bytes_of(&bd);
    let uc = UniCfg::new(1.25, Small::new(2.5), 3.75, [vec4(1.0, 2.0, 3.0, 4.0), vec4(5.0, 6.0, 7.0, 8.0)]);
    let naive_uniform = std::panic::catch_unwind(|| {
        let mut ub = encase::UniformBuffer::new(Vec::<u8>::new());
        ub.write(&UniCfgEncaseNaive { a: 0.0, inner: SmallEncase { x: 0.0 }, b: 0.0, arr: [Vec4::ZERO; 2] }).unwrap();
    });
    println!("\nencase UniformBuffer com struct aninhado SEM #[align(16)]: {}", if naive_uniform.is_err() { "panic em runtime (ver mensagem acima)" } else { "ok" });
    let mut ub = encase::UniformBuffer::new(Vec::<u8>::new());
    ub.write(&UniCfgEncase { a: uc.a, inner: SmallEncase { x: uc.inner.x }, b: uc.b, arr: uc.arr }).unwrap();
    let uenc = ub.into_inner();
    let uni_eq = uenc == bytemuck::bytes_of(&uc);
    println!("\n==== encase vs GpuType (bytemuck) ====");
    println!(
        "Boid   storage: encase {} B, GpuType {} B, bytes iguais: {}",
        enc.len(),
        size_of::<Boid>(),
        boid_eq
    );
    println!(
        "UniCfg uniform: encase {} B (min_size {}), GpuType {} B, bytes iguais: {}",
        uenc.len(),
        <UniCfgEncase as ShaderType>::min_size(),
        size_of::<UniCfg>(),
        uni_eq
    );
    all_ok &= boid_eq && uni_eq;

    if all_ok {
        println!("\nPASS");
        exit.write(AppExit::Success);
    } else {
        println!("\nFAIL");
        exit.write(AppExit::error());
    }
}

// ---------------------------------------------------------------------------
// Render world
// ---------------------------------------------------------------------------

struct GpuCasesPlugin;

impl Plugin for GpuCasesPlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<CasePipelines>()
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
            .add_systems(RenderGraph, dispatch);
    }
}

#[derive(Resource, Default)]
struct CasePipelines(Vec<(BindGroupLayoutDescriptor, CachedComputePipelineId, Option<BindGroup>, usize)>);

fn prepare(
    cases: Option<Res<Cases>>,
    mut pipes: ResMut<CasePipelines>,
    pipeline_cache: Res<PipelineCache>,
    render_device: Res<RenderDevice>,
    gpu_buffers: Res<RenderAssets<GpuShaderBuffer>>,
) {
    let Some(cases) = cases else { return };
    if pipes.0.is_empty() {
        for c in &cases.0 {
            let layout = if c.uniform {
                BindGroupLayoutDescriptor::new(
                    "spike_g",
                    &BindGroupLayoutEntries::sequential(
                        ShaderStages::COMPUTE,
                        (
                            uniform_buffer_sized(false, None),
                            storage_buffer_sized(false, None),
                            storage_buffer_sized(false, None),
                        ),
                    ),
                )
            } else {
                BindGroupLayoutDescriptor::new(
                    "spike_g",
                    &BindGroupLayoutEntries::sequential(
                        ShaderStages::COMPUTE,
                        (
                            storage_buffer_read_only_sized(false, None),
                            storage_buffer_sized(false, None),
                            storage_buffer_sized(false, None),
                        ),
                    ),
                )
            };
            let id = pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some("spike_g".into()),
                layout: vec![layout.clone()],
                shader: c.shader.clone(),
                ..default()
            });
            pipes.0.push((layout, id, None, c.n));
        }
    }
    for (c, p) in cases.0.iter().zip(pipes.0.iter_mut()) {
        if p.2.is_some() {
            continue;
        }
        let (Some(src), Some(dst), Some(extra)) = (gpu_buffers.get(&c.src), gpu_buffers.get(&c.dst), gpu_buffers.get(&c.extra))
        else {
            continue;
        };
        p.2 = Some(render_device.create_bind_group(
            None,
            &pipeline_cache.get_bind_group_layout(&p.0),
            &BindGroupEntries::sequential((
                src.buffer.as_entire_buffer_binding(),
                dst.buffer.as_entire_buffer_binding(),
                extra.buffer.as_entire_buffer_binding(),
            )),
        ));
    }
}

fn dispatch(mut render_context: RenderContext, pipeline_cache: Res<PipelineCache>, pipes: Res<CasePipelines>) {
    let mut pass = render_context
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor { label: Some("spike_g"), ..default() });
    for (_, id, bg, n) in &pipes.0 {
        let (Some(pipeline), Some(bg)) = (pipeline_cache.get_compute_pipeline(*id), bg) else {
            continue;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups((*n as u32).div_ceil(64), 1, 1);
    }
}
