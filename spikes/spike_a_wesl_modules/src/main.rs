//! Spike A: módulos WESL gerados a partir do Rust, registados no `Assets<Shader>` e importados
//! por compute shaders do usuário. Verificação por GPU readback.
//!
//! Casos:
//!  A1  – usuário importa só tipos/consts de `game::boids` (gerado) e declara bindings localmente.
//!  A2  – usuário importa `var`s de binding (`import game::bindings::{boids, params}`) de um módulo
//!        gerado que usa `@group(constants::PRISM_GROUP)`.
//!  A2b – igual, mas `import game::bindings;` e uso qualificado `bindings::boids`.
//!  A2c – fallback: Rust faz merge de AST (declarações geradas + corpo do usuário) num Shader único.
//!  A3  – depois de todos passarem com MAGIC=7, o módulo `game::boids` é re-registado com MAGIC=9:
//!        os pipelines dependentes têm de recompilar sozinhos.
//!  A4  – o módulo gerado é escrito em `target/prism/wesl/game/*.wesl`.
//!
//! Rodar (de `spikes/`): `cargo run -p spike_a_wesl_modules`

use bevy::{
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        gpu_readback::{Readback, ReadbackComplete},
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{storage_buffer_sized, uniform_buffer_sized},
            *,
        },
        renderer::{RenderContext, RenderDevice, RenderGraph},
        storage::{GpuShaderBuffer, ShaderBuffer},
    },
    shader::{ShaderCacheError, ShaderDefVal},
};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;

const N: u32 = 64;

// ---------------------------------------------------------------------------------------------
// "GpuType" escrito à mão (o que o derive geraria). Layout WGSL de `Boid`:
//   position vec3<f32> @ 0 (size 12, align 16), velocity @ 16, flags u32 @ 28 → size 32, align 16.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
struct Boid {
    position: [f32; 3],
    _pad0: u32,
    velocity: [f32; 3],
    flags: u32,
}
const _: () = assert!(size_of::<Boid>() == 32);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    scale: f32,
    count: u32,
    pad0: u32,
    pad1: u32,
}

/// Gerador de WESL "a partir do Rust" (o derive faria isto a partir do layout real).
fn gen_boids_module(magic: f32) -> String {
    format!(
        "// GERADO pelo Prism (spike A) a partir de `struct Boid` em Rust. Não editar.\n\
         struct Boid {{ position: vec3<f32>, velocity: vec3<f32>, flags: u32 }}\n\
         const FLAG_ALIVE: u32 = 1u;\n\
         const MAGIC: f32 = {magic:.1};\n"
    )
}

/// Módulo de bindings gerado: declara `var`s com grupo vindo de `constants::PRISM_GROUP`.
fn gen_bindings_module() -> String {
    "// GERADO pelo Prism (spike A): bindings do kernel. Não editar.\n\
     import game::boids::Boid;\n\
     struct Params { scale: f32, count: u32, pad0: u32, pad1: u32 }\n\
     @group(constants::PRISM_GROUP) @binding(0) var<storage, read_write> boids: array<Boid>;\n\
     @group(constants::PRISM_GROUP) @binding(1) var<uniform> params: Params;\n"
        .to_string()
}

/// Variante para o fallback de concatenação: SEM `import` (usa caminho qualificado inline
/// `game::boids::Boid`) para não colidir com imports que o usuário já faça do mesmo item
/// (1ª tentativa com `import game::boids::Boid;` deu "duplicate declaration of `Boid`").
fn gen_bindings_prefix() -> String {
    "struct Params { scale: f32, count: u32, pad0: u32, pad1: u32 }\n\
     @group(constants::PRISM_GROUP) @binding(0) var<storage, read_write> boids: array<game::boids::Boid>;\n\
     @group(constants::PRISM_GROUP) @binding(1) var<uniform> params: Params;\n"
        .to_string()
}

/// Fallback A2c: merge de AST (wesl::syntax) — imports de ambos no topo, depois declarações
/// geradas, depois as do usuário. Não é um preprocessador textual.
fn merge_prefix(generated: &str, user: &str) -> String {
    use wesl::syntax::TranslationUnit;
    let g: TranslationUnit = generated.parse().expect("generated parse");
    let u: TranslationUnit = user.parse().expect("user parse");
    let mut out = TranslationUnit::default();
    out.imports.extend(g.imports);
    out.imports.extend(u.imports);
    out.global_directives.extend(g.global_directives);
    out.global_directives.extend(u.global_directives);
    out.global_declarations.extend(g.global_declarations);
    out.global_declarations.extend(u.global_declarations);
    out.to_string()
}

const BOIDS_PATH: &str = "embedded://game/boids.wesl";
const BINDINGS_PATH: &str = "embedded://game/bindings.wesl";

// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct CaseDesc {
    name: &'static str,
    shader: Handle<Shader>,
    buffer: Handle<ShaderBuffer>,
    group: u32,
    scale: f32,
}

#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
struct Cases(Vec<CaseDesc>);

#[derive(Resource)]
struct Generated {
    boids: Handle<Shader>,
    _bindings: Handle<Shader>,
}

/// Último MAGIC observado (com o resto dos dados válido) por caso.
#[derive(Resource, Default)]
struct Status {
    observed: HashMap<&'static str, f32>,
    phase: u32,
    frame: u32,
    phase_start: u32,
}

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            ExtractResourcePlugin::<Cases>::default(),
            SpikePlugin,
            spike_common::ExitAfterFrames(1200), // rede de segurança
        ))
        .init_resource::<Status>()
        .add_systems(Startup, setup)
        .add_systems(Update, drive)
        .run();
}

struct SpikePlugin;
impl Plugin for SpikePlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
            .add_systems(RenderGraph, dispatch);
    }
}

fn setup(
    mut commands: Commands,
    mut shaders: ResMut<Assets<Shader>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    asset_server: Res<AssetServer>,
) {
    // 1) Registo dos módulos gerados: Shader::from_wesl com caminho `embedded://game/x.wesl`
    //    → import_path = ShaderImport::Custom("game::x") → importável como `game::x`.
    let boids = shaders.add(Shader::from_wesl(gen_boids_module(7.0), BOIDS_PATH));
    let bindings = shaders.add(Shader::from_wesl(gen_bindings_module(), BINDINGS_PATH));
    info!(
        "registered generated modules: {:?} / {:?}",
        shaders.get(&boids).unwrap().import_path,
        shaders.get(&bindings).unwrap().import_path
    );

    // 2) Fallback A2c: shader combinado construído no Rust.
    let body_path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/shaders/a2c_body.wesl");
    let body = std::fs::read_to_string(body_path).unwrap();
    let combined_src = merge_prefix(&gen_bindings_prefix(), &body);
    println!("---- A2c combined source ----\n{combined_src}\n-----------------------------");
    let combined = shaders.add(Shader::from_wesl(combined_src, "embedded://spike_a/a2c_combined.wesl"));

    let cases = [
        ("A1", asset_server.load("shaders/a1_types.wesl"), 0, 1.5),
        ("A2", asset_server.load("shaders/a2_import_vars.wesl"), 1, 2.5),
        ("A2b", asset_server.load("shaders/a2b_module_qualified.wesl"), 1, 3.5),
        ("A2c", combined, 1, 4.5),
    ];

    let mut descs = Vec::new();
    for (name, shader, group, scale) in cases {
        let mut buf = ShaderBuffer::from(vec![Boid::default(); N as usize]);
        buf.buffer_usage |= BufferUsages::COPY_SRC;
        let buffer = buffers.add(buf);
        commands.spawn(Readback::buffer(buffer.clone())).observe(
            move |ev: On<ReadbackComplete>, mut st: ResMut<Status>| {
                let data: Vec<Boid> = bytemuck::pod_collect_to_vec(&ev.data);
                if let Some(magic) = check(&data, scale) {
                    st.observed.insert(name, magic);
                }
            },
        );
        descs.push(CaseDesc { name, shader, buffer, group, scale });
    }
    commands.insert_resource(Cases(descs));
    commands.insert_resource(Generated { boids, _bindings: bindings });
}

/// Verifica o conteúdo escrito pelo kernel; devolve MAGIC se tudo bater.
fn check(data: &[Boid], scale: f32) -> Option<f32> {
    if data.len() != N as usize {
        return None;
    }
    let magic = data[0].position[1];
    if magic == 0.0 {
        return None;
    }
    for (i, b) in data.iter().enumerate() {
        let f = i as f32;
        let ok = b.position == [f, magic, scale]
            && b.velocity == [f, 2.0 * f, 3.0 * f]
            && b.flags == (1 | ((i as u32) << 8));
        if !ok {
            return None;
        }
    }
    Some(magic)
}

fn drive(
    mut st: ResMut<Status>,
    cases: Res<Cases>,
    generated: Res<Generated>,
    mut shaders: ResMut<Assets<Shader>>,
    mut exit: MessageWriter<AppExit>,
) {
    st.frame += 1;
    let target = if st.phase == 0 { 7.0 } else { 9.0 };
    let pending: Vec<_> = cases
        .0
        .iter()
        .filter(|c| st.observed.get(c.name) != Some(&target))
        .map(|c| c.name)
        .collect();
    if pending.is_empty() {
        if st.phase == 0 {
            for c in &cases.0 {
                println!("PASS {}: readback ok (MAGIC=7, scale={}) at frame {}", c.name, c.scale, st.frame);
            }
            // A4: escrever os módulos gerados em disco para o wgsl-analyzer.
            let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/prism/wesl/game");
            std::fs::create_dir_all(root).unwrap();
            std::fs::write(format!("{root}/boids.wesl"), gen_boids_module(7.0)).unwrap();
            std::fs::write(format!("{root}/bindings.wesl"), gen_bindings_module()).unwrap();
            // Torna a pasta um "pacote" WESL (formato de wesl-0.6 toml_cfg.rs) para o LSP.
            std::fs::write(format!("{root}/wesl.toml"), "edition = \"2026_pre\"\nroot = \".\"\n").unwrap();
            println!("PASS A4: wrote {root}/{{boids,bindings}}.wesl + wesl.toml");
            // A3: re-registar `game::boids` com outro conteúdo (mesmo AssetId).
            let id = generated.boids.id();
            shaders.insert(id, Shader::from_wesl(gen_boids_module(9.0), BOIDS_PATH)).unwrap();
            println!("A3: replaced game::boids (MAGIC 7 -> 9) at frame {}", st.frame);
            st.phase = 1;
            st.phase_start = st.frame;
        } else {
            println!(
                "PASS A3: all dependent pipelines recompiled and observed MAGIC=9 after {} frames",
                st.frame - st.phase_start
            );
            exit.write(AppExit::Success);
        }
    } else if st.frame - st.phase_start > 600 {
        println!("FAIL phase {}: pending {:?} (observed {:?})", st.phase, pending, st.observed);
        exit.write(AppExit::from_code(1));
    }
}

// ----------------------------------- render world --------------------------------------------

struct CasePipeline {
    layouts: Vec<BindGroupLayoutDescriptor>,
    pipeline: CachedComputePipelineId,
    uniform: Buffer,
    bind_groups: Vec<BindGroup>,
    reported_err: bool,
}

#[derive(Resource, Default)]
struct Pipelines(Vec<CasePipeline>);

fn prepare(
    mut commands: Commands,
    cases: Option<Res<Cases>>,
    pipelines: Option<ResMut<Pipelines>>,
    pipeline_cache: Res<PipelineCache>,
    render_device: Res<RenderDevice>,
    gpu_buffers: Res<RenderAssets<GpuShaderBuffer>>,
) {
    let Some(cases) = cases else { return };
    let Some(mut pipelines) = pipelines else {
        let mut v = Vec::new();
        for c in &cases.0 {
            let layout = BindGroupLayoutDescriptor::new(
                c.name,
                &BindGroupLayoutEntries::sequential(
                    ShaderStages::COMPUTE,
                    (storage_buffer_sized(false, None), uniform_buffer_sized(false, None)),
                ),
            );
            let mut layouts = vec![BindGroupLayoutDescriptor::new("empty", &[]); c.group as usize];
            layouts.push(layout);
            let pipeline = pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(c.name.into()),
                layout: layouts.clone(),
                shader: c.shader.clone(),
                shader_defs: vec![ShaderDefVal::UInt("PRISM_GROUP".into(), c.group)],
                ..default()
            });
            let uniform = render_device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some("params"),
                contents: bytemuck::bytes_of(&Params { scale: c.scale, count: N, pad0: 0, pad1: 0 }),
                usage: BufferUsages::UNIFORM,
            });
            v.push(CasePipeline { layouts, pipeline, uniform, bind_groups: vec![], reported_err: false });
        }
        commands.insert_resource(Pipelines(v));
        return;
    };

    for (c, p) in cases.0.iter().zip(pipelines.0.iter_mut()) {
        if let CachedPipelineState::Err(err) = pipeline_cache.get_compute_pipeline_state(p.pipeline)
            && !matches!(err, ShaderCacheError::ShaderImportNotYetAvailable | ShaderCacheError::ShaderNotLoaded(_))
            && !p.reported_err
        {
            p.reported_err = true;
            println!("PIPELINE ERROR {}: {err}", c.name);
        }
        if !p.bind_groups.is_empty() {
            continue;
        }
        let Some(buf) = gpu_buffers.get(&c.buffer) else { continue };
        let mut groups = Vec::new();
        for (gi, l) in p.layouts.iter().enumerate() {
            let bgl = pipeline_cache.get_bind_group_layout(l);
            let bg = if gi as u32 == c.group {
                render_device.create_bind_group(
                    None,
                    &bgl,
                    &BindGroupEntries::sequential((
                        buf.buffer.as_entire_buffer_binding(),
                        p.uniform.as_entire_buffer_binding(),
                    )),
                )
            } else {
                render_device.create_bind_group(None, &bgl, &[])
            };
            groups.push(bg);
        }
        p.bind_groups = groups;
    }
}

fn dispatch(
    mut render_context: RenderContext,
    pipeline_cache: Res<PipelineCache>,
    pipelines: Option<Res<Pipelines>>,
) {
    let Some(pipelines) = pipelines else { return };
    for p in &pipelines.0 {
        if p.bind_groups.is_empty() {
            continue;
        }
        let Some(pipeline) = pipeline_cache.get_compute_pipeline(p.pipeline) else { continue };
        let mut pass = render_context
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor { label: Some("spike_a"), ..default() });
        pass.set_pipeline(pipeline);
        for (i, bg) in p.bind_groups.iter().enumerate() {
            pass.set_bind_group(i as u32, bg, &[]);
        }
        pass.dispatch_workgroups(N.div_ceil(64), 1, 1);
    }
}
