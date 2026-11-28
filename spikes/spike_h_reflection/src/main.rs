//! Spike H: reflection of the ALREADY COMPOSED module (WESL → WGSL → naga) + error mapping.
//!
//! Part 1 (CPU): composes `shaders/h_user.wesl` with the SAME resolver as Bevy
//!   (`bevy::shader::ShaderResolver`) and the SAME `wesl::CompileOptions` as `ShaderCache::get`,
//!   validates with naga and prints the reflection (bindings, entry points, overrides, structs).
//! Part 2 (CPU): Rust↔shader mismatch (naga stride vs Rust `size_of`).
//! Part 3 (CPU): errors — what naga reports about the composed WGSL and Prism's remapping
//!   to the original `.wesl` via the wesl sourcemap + parser spans.
//! Part 4 (GPU/Bevy): the same broken shaders in a real pipeline; prints the
//!   `CachedPipelineState::Err(ShaderCacheError)` that Bevy produces.
//!
//! Run (from `spikes/`): `cargo run -p spike_h_reflection`

use bevy::{
    asset::uuid::Uuid,
    platform::collections::HashMap,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_resource::{
            binding_types::{storage_buffer_sized, uniform_buffer_sized},
            *,
        },
    },
    shader::{ShaderCacheError, ShaderDefVal, ShaderImport, ShaderResolver},
};
use naga::common::wgsl::TypeContext;
use wesl::sourcemap::SourceMap;
use wesl::syntax::{GlobalDeclaration, ModulePath, PathOrigin, TranslationUnit};

const BROKEN: [&str; 4] = [
    "h_broken_type.wesl",
    "h_broken_ident.wesl",
    "h_broken_import.wesl",
    "h_broken_syntax.wesl",
];

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

fn gen_boids_module() -> String {
    "// GENERATED: game::boids\n\
     struct Boid { position: vec3<f32>, velocity: vec3<f32>, flags: u32 }\n\
     const FLAG_ALIVE: u32 = 1u;\n\
     const MAGIC: f32 = 7.0;\n"
        .into()
}
fn gen_bindings_module() -> String {
    "// GENERATED: game::bindings\n\
     import game::boids::Boid;\n\
     struct Params { scale: f32, count: u32, pad0: u32, pad1: u32 }\n\
     @group(constants::PRISM_GROUP) @binding(0) var<storage, read_write> boids: array<Boid>;\n\
     @group(constants::PRISM_GROUP) @binding(1) var<uniform> params: Params;\n"
        .into()
}

/// Replica of `bevy_shader::shader_cache::wesl_module_path` (which is `pub(crate)`).
fn module_path(import: &ShaderImport) -> ModulePath {
    match import {
        ShaderImport::Custom(name) => {
            let mut s = name.split("::");
            let pkg = s.next().unwrap().to_string();
            ModulePath::new(PathOrigin::Package(pkg), s.map(str::to_string).collect())
        }
        ShaderImport::AssetPath(p) => ModulePath::new(
            PathOrigin::Absolute,
            p.split('/').filter(|c| !c.is_empty()).map(str::to_string).collect(),
        ),
    }
}

/// A "mini ShaderCache": registers shaders and composes them the way Bevy does.
struct Composer {
    shaders: HashMap<AssetId<Shader>, Shader>,
    paths: HashMap<ModulePath, AssetId<Shader>>,
    n: u128,
}
impl Composer {
    fn new() -> Self {
        Self { shaders: HashMap::default(), paths: HashMap::default(), n: 1 }
    }
    fn add(&mut self, shader: Shader) -> ModulePath {
        self.n += 1;
        let id = AssetId::Uuid { uuid: Uuid::from_u128(self.n) };
        let mp = module_path(&shader.import_path);
        self.paths.insert(mp.clone(), id);
        self.shaders.insert(id, shader);
        mp
    }
    /// Same options as `ShaderCache::get` (bevy_shader-0.20.1/src/shader_cache.rs:223-228).
    fn compose(&self, main: &ModulePath, constants: &str) -> Result<wesl::CompileResult, wesl::Error> {
        let opts = wesl::CompileOptions {
            imports: true,
            condcomp: true,
            visibility: false,
            ..Default::default()
        };
        let resolver = ShaderResolver::new(&self.paths, &self.shaders, constants);
        wesl::compile(main, &opts, &resolver)
    }
}

fn load_user(c: &mut Composer, file: &str) -> (ModulePath, String) {
    let src = std::fs::read_to_string(format!("{ASSETS}/shaders/{file}")).unwrap();
    // Same constructor the ShaderLoader uses for `.wesl` files coming from disk.
    (c.add(Shader::from_wesl(src.clone(), format!("shaders/{file}"))), src)
}

fn main() {
    let mut c = Composer::new();
    c.add(Shader::from_wesl(gen_boids_module(), "embedded://game/boids.wesl"));
    c.add(Shader::from_wesl(gen_bindings_module(), "embedded://game/bindings.wesl"));
    let constants = "const PRISM_GROUP = 1;\n"; // what Bevy generates from ShaderDefVal::UInt

    // ---------------------------------------------------------------- Part 1: reflection
    println!("================ H1: reflection of the composed module ================");
    let (main_path, _) = load_user(&mut c, "h_user.wesl");
    let composed = c.compose(&main_path, constants).expect("compose h_user");
    let wgsl = composed.to_string();
    println!("---- composed WGSL ({} bytes) ----\n{wgsl}\n----", wgsl.len());
    let module = naga::front::wgsl::parse_str(&wgsl).expect("naga parse");
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module);
    println!("naga validation: {}", if info.is_ok() { "OK" } else { "FAILED" });
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).unwrap();
    let ty_str = |h| module.types.type_to_string(h);

    println!("\n{:<6}{:<8}{:<34}{:<14}{}", "group", "binding", "name", "space", "type");
    for (_, gv) in module.global_variables.iter() {
        let Some(rb) = &gv.binding else { continue };
        let space = match gv.space {
            naga::AddressSpace::Storage { access } if access.contains(naga::StorageAccess::STORE) => {
                "storage,rw".to_string()
            }
            naga::AddressSpace::Storage { .. } => "storage,read".into(),
            naga::AddressSpace::Uniform => "uniform".into(),
            naga::AddressSpace::Handle => "handle".into(),
            s => format!("{s:?}"),
        };
        println!(
            "{:<6}{:<8}{:<34}{:<14}{}",
            rb.group,
            rb.binding,
            gv.name.as_deref().unwrap_or("?"),
            space,
            ty_str(gv.ty)
        );
    }
    println!("\nentry points:");
    for ep in &module.entry_points {
        println!("  {:?} {} @workgroup_size{:?}", ep.stage, ep.name, ep.workgroup_size);
    }
    println!("overrides:");
    for (_, o) in module.overrides.iter() {
        println!("  {} : {} (id {:?}, has_default={})", o.name.as_deref().unwrap_or("?"), ty_str(o.ty), o.id, o.init.is_some());
    }
    println!("structs (naga Layouter):");
    for (h, t) in module.types.iter() {
        if let naga::TypeInner::Struct { members, span } = &t.inner {
            let l = &layouter[h];
            println!("  struct {} size={} span={} align={:?}", t.name.as_deref().unwrap_or("?"), l.size, span, l.alignment);
            for m in members {
                println!(
                    "    +{:<4} {:<10} {} (size {})",
                    m.offset,
                    m.name.as_deref().unwrap_or("?"),
                    ty_str(m.ty),
                    layouter[m.ty].size
                );
            }
        }
    }
    // Sourcemap: mangled name -> (module, original name)
    if let Some(sm) = &composed.sourcemap {
        println!("sourcemap (mangled -> origin):");
        for name in ["game_boids_Boid", "_7game_5boids_4Boid", "game_bindings_boids"] {
            if let Some(e) = sm.item(name) {
                println!("  {name} -> {}::{}", e.path, e.name);
            }
        }
        for line in wgsl.lines().filter(|l| l.starts_with("struct ") || l.contains("var<")) {
            let ident = line
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .filter(|s| !s.is_empty())
                .find(|w| sm.item(w).is_some());
            if let Some(w) = ident {
                let e = sm.item(w).unwrap();
                println!("  {w} -> {}::{} ({:?})", e.path, e.name, sm.display_name(&e.path));
            }
        }
    }

    // ---------------------------------------------------------------- Part 2: mismatch
    println!("\n================ H3: Rust <-> shader mismatch ================");
    #[repr(C)]
    struct RustLocal {
        _a: f32,
        _b: [f32; 3],
        _c: [f32; 2],
    }
    let rust_side: [(&str, usize, &str); 2] = [
        ("positions", size_of::<Vec3>(), "GpuBuffer<Vec3>"),
        ("locals", size_of::<RustLocal>(), "GpuBuffer<RustLocal{f32,[f32;3],[f32;2]}>"),
    ];
    for (name, rust_size, rust_ty) in rust_side {
        let gv = module.global_variables.iter().find(|(_, g)| g.name.as_deref() == Some(name)).unwrap().1;
        let naga::TypeInner::Array { base, stride, .. } = module.types[gv.ty].inner else { unreachable!() };
        let verdict = if stride as usize == rust_size { "OK" } else { "MISMATCH" };
        println!(
            "{verdict}: binding `{name}`: shader `{}` stride={} (elem size {}, align {:?}) vs Rust {rust_ty} size_of={rust_size}",
            ty_str(gv.ty),
            stride,
            layouter[base].size,
            layouter[base].alignment
        );
    }

    // ---------------------------------------------------------------- Part 3: errors
    for file in BROKEN {
        println!("\n================ H2: {file} ================");
        let (path, _) = load_user(&mut c, file);
        match c.compose(&path, constants) {
            Err(e) => {
                let d = e.diagnostic();
                println!("wesl compose FAILED (Bevy would give ProcessShaderError with this text):\n{}", d.render_plain());
                println!(
                    "diagnostic detail: module={:?} display={:?} decl={:?} span={:?}",
                    d.detail.module_path.as_ref().map(|p| p.to_string()),
                    d.detail.display_name,
                    d.detail.declaration,
                    d.detail.span
                );
            }
            Ok(res) => {
                println!("wesl compose: OK (Bevy's WESL does no type-check/local name resolution)");
                let out = res.to_string();
                match naga::front::wgsl::parse_str(&out) {
                    Ok(_) => println!("UNEXPECTED: naga accepted"),
                    Err(err) => {
                        println!("---- naga (as wgpu/Bevy see it; file = composed WGSL) ----");
                        println!("{}", err.emit_to_string_with_path(&out, "wgsl"));
                        let loc = err.location(&out).unwrap();
                        println!("naga location in COMPOSED source: line {} col {}", loc.line_number, loc.line_position);
                        let span = err.labels().next().unwrap().0.to_range().unwrap();
                        match prism_map(&res, &out, span) {
                            Some(m) => println!("PRISM MAPPED -> {m}"),
                            None => println!("PRISM MAP FAILED"),
                        }
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- Part 4: real Bevy
    println!("\n================ H2c: what Bevy reports (real pipeline) ================");
    App::new()
        .add_plugins((DefaultPlugins, BrokenPlugin, spike_common::ExitAfterFrames(300)))
        .add_systems(Startup, setup_bevy)
        .run();
}

/// Prism mapping: naga span in the composed WGSL -> file/line of the original `.wesl`.
/// 1) finds the composed global declaration that contains the span (wesl parser, with spans);
/// 2) translates the (mangled) name to (module, name) via the wesl sourcemap;
/// 3) finds the same declaration in the original source and, inside it, the line whose text
///    (with names demangled and whitespace normalized) matches the composed line.
fn prism_map(res: &wesl::CompileResult, out: &str, span: std::ops::Range<usize>) -> Option<String> {
    let sm = res.sourcemap.as_ref()?;
    let tu: TranslationUnit = out.parse().ok()?;
    let decl_name = |d: &GlobalDeclaration| -> Option<String> {
        Some(match d {
            GlobalDeclaration::Declaration(x) => x.ident.to_string(),
            GlobalDeclaration::Struct(x) => x.ident.to_string(),
            GlobalDeclaration::Function(x) => x.ident.to_string(),
            GlobalDeclaration::TypeAlias(x) => x.ident.to_string(),
            _ => return None,
        })
    };
    let node = tu.global_declarations.iter().find(|n| {
        let s = n.span();
        s.start <= span.start && span.end <= s.end
    })?;
    let composed_name = decl_name(node)?;
    let (mpath, orig_name) = match sm.item(&composed_name) {
        Some(e) => (e.path.clone(), e.name.clone()),
        None => (res.modules.first()?.path.clone(), composed_name.clone()), // main is not mangled
    };
    let orig_src = sm.source(&mpath).or(sm.default_source())?;
    let display = sm.display_name(&mpath).unwrap_or("?").to_string();
    let orig_tu: TranslationUnit = orig_src.parse().ok()?;
    let orig_node = orig_tu.global_declarations.iter().find(|n| decl_name(n).as_deref() == Some(&orig_name))?;
    let os = orig_node.span();

    // composed error line, demangled + normalized
    let line_start = out[..span.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = out[span.start..].find('\n').map_or(out.len(), |i| span.start + i);
    let norm = |s: &str| -> String {
        let s = s.split("//").next().unwrap_or("");
        let mut r = String::new();
        for tok in s.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')) {
            if tok.is_empty() {
                continue;
            }
            r.push_str(sm.item(tok).map(|e| e.name.as_str()).unwrap_or(tok));
            r.push(' ');
        }
        r
    };
    let needle = norm(&out[line_start..line_end]);
    let col_in_line = span.start - line_start;
    let mut off = os.start;
    for line in orig_src[os.start..os.end].split_inclusive('\n') {
        if norm(line) == needle {
            let lineno = orig_src[..off].matches('\n').count() + 1;
            let indent = line.len() - line.trim_start().len();
            let composed_indent = out[line_start..line_end].len() - out[line_start..line_end].trim_start().len();
            let col = indent + col_in_line.saturating_sub(composed_indent) + 1;
            return Some(format!(
                "{display}:{lineno}:{col} (decl `{orig_name}` in `{mpath}`; line: `{}`)",
                line.trim()
            ));
        }
        off += line.len();
    }
    let lineno = orig_src[..os.start].matches('\n').count() + 1;
    Some(format!("{display}:{lineno} (declaration level only: `{orig_name}`)"))
}

// ------------------------------------------- Bevy: real pipelines with broken shaders

#[derive(Resource, Clone, bevy::render::extract_resource::ExtractResource)]
#[extract_app(RenderApp)]
struct Broken(Vec<(&'static str, Handle<Shader>)>);

#[derive(Resource)]
struct Keep(#[allow(dead_code)] Vec<Handle<Shader>>);

fn setup_bevy(mut commands: Commands, mut shaders: ResMut<Assets<Shader>>, server: Res<AssetServer>) {
    let a = shaders.add(Shader::from_wesl(gen_boids_module(), "embedded://game/boids.wesl"));
    let b = shaders.add(Shader::from_wesl(gen_bindings_module(), "embedded://game/bindings.wesl"));
    commands.insert_resource(Keep(vec![a, b]));
    let mut v: Vec<(&'static str, Handle<Shader>)> =
        BROKEN.iter().map(|f| (*f, server.load(format!("shaders/{f}")))).collect();
    v.push(("h_broken_module.wesl", server.load("shaders/h_broken_module.wesl")));
    commands.insert_resource(Broken(v));
}

struct BrokenPlugin;
impl Plugin for BrokenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bevy::render::extract_resource::ExtractResourcePlugin::<Broken>::default());
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(Render, queue_and_report.in_set(RenderSystems::Prepare));
    }
}

#[derive(Default)]
struct Q {
    ids: Vec<(&'static str, CachedComputePipelineId, bool)>,
}

fn queue_and_report(
    broken: Option<Res<Broken>>,
    cache: Res<PipelineCache>,
    mut q: Local<Q>,
    mut frame: Local<u32>,
) {
    let Some(broken) = broken else { return };
    *frame += 1;
    if *frame == 250 {
        for (name, id, done) in &q.ids {
            if !*done {
                println!("BEVY {name}: still not reported after 250 frames; state = {:?}", cache.get_compute_pipeline_state(*id));
            }
        }
    }
    if q.ids.is_empty() {
        for (name, shader) in &broken.0 {
            let layout = BindGroupLayoutDescriptor::new(
                "g1",
                &BindGroupLayoutEntries::sequential(
                    ShaderStages::COMPUTE,
                    (storage_buffer_sized(false, None), uniform_buffer_sized(false, None)),
                ),
            );
            let id = cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some((*name).into()),
                layout: vec![BindGroupLayoutDescriptor::new("empty", &[]), layout],
                shader: shader.clone(),
                shader_defs: vec![ShaderDefVal::UInt("PRISM_GROUP".into(), 1)],
                ..default()
            });
            q.ids.push((name, id, false));
        }
    }
    for (name, id, done) in q.ids.iter_mut() {
        if *done {
            continue;
        }
        if let CachedPipelineState::Err(e) = cache.get_compute_pipeline_state(*id) {
            if matches!(e, ShaderCacheError::ShaderNotLoaded(_) | ShaderCacheError::ShaderImportNotYetAvailable) {
                continue;
            }
            *done = true;
            let variant = match e {
                ShaderCacheError::ProcessShaderError(_) => "ProcessShaderError",
                ShaderCacheError::CreateShaderModule(_) => "CreateShaderModule",
                _ => "other",
            };
            println!("BEVY {name}: CachedPipelineState::Err(ShaderCacheError::{variant}):\n{e}\n");
        }
    }
}
