//! Export (proposal §4.3, session G9): **"Convert to code"** and **"Publish as node"**.
//!
//! [`export`] turns a graph into the two files a project keeps once it stops following the graph:
//!
//! - `<name>.wesl`: the live compile's text with the `Exported from ..` header
//!   ([`Mode::Export`]); a subgraph the graph calls stays a function of the module;
//! - `<name>.rs`: a **snippet** (Prism does not compile it) with the derive struct whose
//!   fields are the graph's properties, one attribute each (§2.3's table read backwards), the
//!   derive's own attribute (`#[material(..)]`, `#[post(..)]` or `#[particles(..)]`) from the
//!   settings, a constructor with the graph's defaults and the `add_*` call.
//!
//! Every kind has both files: `Surface` (the 3D `SurfaceMaterial`), `Post` (a
//! `PostProcessMaterial`), `Particle` (a `ParticleModule`), `Light` (the module's `light()` and
//! `ambient()`, with the fields of the params they read) and `Subgraph` (its function). The way is
//! **one-directional** on purpose (principle 2): there is no WESL-to-graph import.
//!
//! [`publish_node`] is the other export: a subgraph written as an **annotated `@node` WESL
//! function**, so it is a library function of the project, callable from hand-written code and
//! present in the palette on the next scan (§3.3's "Publish as node", the loop with §3.2).
//!
//! Both are pure functions of the graph, the library and the store, like [`compile`].

use crate::compile::{CompileOptions, Compiled, Mode, compile};
use crate::diag::{GraphDiagnostic, code};
use crate::library::{NodeLibrary, Requirement, StageReq};
use crate::lit::{Lit, write_f32};
use crate::model::*;
use crate::store::GraphStore;
use crate::ty::{Dim, Scalar, Ty};

/// What to export.
#[derive(Clone, Debug, Default)]
pub struct ExportOptions {
    /// The asset path of the graph (`materials/rock.pgraph`): the header, the folder the files go
    /// to and the `shader = ".."` of the snippet.
    pub path: String,
    /// The name of the exported module and of the files; the graph's own name (its host's, when
    /// it has one) when `None`. A different name is what lets the exported material live in an
    /// app next to the graph it came from (two materials of one name draw from one instance
    /// buffer).
    pub name: Option<String>,
    /// The subgraphs, the shared light graph and the light module the graph names.
    pub store: GraphStore,
}

/// The two files of "Convert to code".
#[derive(Clone, Debug)]
pub struct Exported {
    /// The module name (`rock`): what `prism_generated::<name>` says in the WESL.
    pub name: String,
    /// The file name of the WESL (`rock.wesl`), to write next to the graph.
    pub wesl_file: String,
    /// The WESL text.
    pub wesl: String,
    /// The file name of the snippet (`rock.rs`).
    pub rust_file: String,
    /// The Rust snippet.
    pub rust: String,
    /// The warnings of the compile.
    pub diagnostics: Vec<GraphDiagnostic>,
}

/// "Publish as node": a subgraph as one annotated WESL module.
#[derive(Clone, Debug)]
pub struct Published {
    /// The function's name (the node's WESL name).
    pub function: String,
    /// The file name (`wet_grade.wesl`), to write under one of the library roots
    /// (`NodeLibrarySettings::roots`: `nodes`, `shaders/nodes`, `materials/nodes`).
    pub file: String,
    /// The WESL text, with `/// @node(..)`.
    pub wesl: String,
    /// The warnings of the compile.
    pub diagnostics: Vec<GraphDiagnostic>,
}

/// The asset folder of `path` (`materials/` for `materials/rock.pgraph`, empty for a bare name).
fn folder(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..=i])
}

/// The graph with the module name `name` (its host's when it has one) and a name at all.
fn named(graph: &Graph, name: Option<&str>, path: &str) -> Graph {
    let mut g = graph.clone();
    if let Some(n) = name.filter(|n| !n.is_empty()) {
        g.name = n.to_string();
        if g.host.is_some() {
            g.host = Some(n.to_string());
        }
    } else if g.name.is_empty() {
        g.name = crate::default_name(path);
    }
    g
}

/// "Convert to code" (§4.3): the WESL and the Rust snippet of `graph`.
///
/// `Err` has the diagnostics of a compile that failed (nothing is written for a graph that does
/// not compile); the warnings of one that did come back in [`Exported::diagnostics`].
pub fn export(
    graph: &Graph,
    library: &NodeLibrary,
    options: &ExportOptions,
) -> Result<Exported, Vec<GraphDiagnostic>> {
    let g = named(graph, options.name.as_deref(), &options.path);
    let name = g.module_name().to_string();
    let compiled = compile_export(&g, library, options);
    if !compiled.ok() {
        return Err(compiled.diagnostics);
    }
    let dir = folder(&options.path);
    let wesl_file = format!("{name}.wesl");
    let shader = format!("{dir}{wesl_file}");
    let rust = rust_snippet(&g, &name, &shader, &options.path, &compiled);
    Ok(Exported {
        wesl_file,
        wesl: compiled.wesl,
        rust_file: format!("{name}.rs"),
        rust,
        name,
        diagnostics: compiled.diagnostics,
    })
}

fn compile_export(g: &Graph, library: &NodeLibrary, options: &ExportOptions) -> Compiled {
    compile(
        g,
        library,
        &CompileOptions {
            path: options.path.clone(),
            mode: Mode::Export,
            store: options.store.clone(),
            ..CompileOptions::default()
        },
    )
}

// ---- the Rust snippet ----------------------------------------------------------------------

/// `rock_exported` as `RockExported`.
fn pascal(s: &str) -> String {
    s.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next().map_or(String::new(), |f| {
                f.to_ascii_uppercase().to_string() + c.as_str()
            })
        })
        .collect()
}

/// The derive's own `snake_case` of a type name (`RockExported` is `rock_exported`).
fn snake_case(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let prev_lower =
                i > 0 && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit());
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            let prev_upper = i > 0 && chars[i - 1].is_ascii_uppercase();
            if i > 0 && (prev_lower || (prev_upper && next_lower)) {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The Rust type of a property's field.
fn rust_ty(ty: Ty) -> String {
    match ty {
        Ty::Scalar(Scalar::F32) => "f32".into(),
        Ty::Scalar(Scalar::I32) => "i32".into(),
        Ty::Scalar(Scalar::U32) => "u32".into(),
        Ty::Scalar(Scalar::Bool) => "bool".into(),
        Ty::Vec(n, Scalar::F32) => format!("Vec{n}"),
        Ty::Vec(n, Scalar::I32) => format!("IVec{n}"),
        Ty::Vec(n, Scalar::U32) => format!("UVec{n}"),
        Ty::Vec(n, Scalar::Bool) => format!("BVec{n}"),
        Ty::Mat(n) => format!("Mat{n}"),
        Ty::Color => "LinearRgba".into(),
        Ty::Texture(_) => "Handle<Image>".into(),
    }
}

/// A literal as Rust source of the field's type.
fn rust_lit(lit: &Lit, ty: Ty) -> String {
    let f = |x: &f32| write_f32(*x);
    fn list<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
        v.iter().map(f).collect::<Vec<_>>().join(", ")
    }
    match lit {
        Lit::F32(x) => f(x),
        Lit::I32(x) => x.to_string(),
        Lit::U32(x) => x.to_string(),
        Lit::Bool(b) => b.to_string(),
        Lit::Vec(v) => format!("Vec{}::new({})", v.len(), list(v, f)),
        Lit::Rgba(v) if ty == Ty::Color => format!("LinearRgba::new({})", list(v, f)),
        Lit::Rgba(v) => format!("Vec4::new({})", list(v, f)),
        Lit::IVec(v) => format!("IVec{}::new({})", v.len(), list(v, i32::to_string)),
        Lit::UVec(v) => format!("UVec{}::new({})", v.len(), list(v, u32::to_string)),
        Lit::BVec(v) => format!("BVec{}::new({})", v.len(), list(v, bool::to_string)),
        Lit::Mat4(v) => format!("Mat4::from_cols_array(&[{}])", list(v, f)),
    }
}

/// One field of the struct: its attribute lines, the field, and the value `new()` gives it.
struct Field {
    attrs: Vec<String>,
    name: String,
    ty: String,
    init: String,
    /// Extra items the field needs above the struct (an enum for an enum variant).
    extra: Option<String>,
    comment: Option<String>,
}

impl Field {
    fn new(attr: String, name: &str, ty: String, init: String) -> Self {
        Self {
            attrs: vec![attr],
            name: name.to_string(),
            ty,
            init,
            extra: None,
            comment: None,
        }
    }
}

fn range_attr(ui: Option<Ui>) -> String {
    match ui {
        Some(Ui::Range(a, b)) => format!("(range = {}..={})", write_f32(a), write_f32(b)),
        None => String::new(),
    }
}

fn texture_dim(d: Dim) -> &'static str {
    match d {
        Dim::D2 => "2d",
        Dim::D3 => "3d",
        Dim::Cube => "cube",
        Dim::D2Array => "2d_array",
    }
}

/// The enum a `Variant` with `values` is, and its field.
fn enum_field(name: &str, values: &[String], default: &Lit) -> Field {
    let ty_name = pascal(name);
    let index = match default {
        Lit::U32(i) => *i as usize,
        Lit::I32(i) => (*i).max(0) as usize,
        _ => 0,
    }
    .min(values.len().saturating_sub(1));
    let mut e = String::from(
        "#[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]\n#[repr(u32)]\n",
    );
    e.push_str(&format!("enum {ty_name} {{\n"));
    for (i, v) in values.iter().enumerate() {
        if i == index {
            e.push_str("    #[default]\n");
        }
        e.push_str(&format!("    {},\n", pascal(v)));
    }
    e.push('}');
    let mut f = Field::new(
        "#[variant]".into(),
        name,
        ty_name.clone(),
        format!("{ty_name}::{}", pascal(&values[index])),
    );
    f.extra = Some(e);
    f
}

fn fields_of(props: &[Property]) -> Vec<Field> {
    props
        .iter()
        .filter_map(|p| {
            Some(match p {
                Property::Param {
                    name,
                    ty,
                    default,
                    ui,
                    ..
                } => Field::new(
                    format!("#[param{}]", range_attr(*ui)),
                    name,
                    rust_ty(*ty),
                    rust_lit(default, *ty),
                ),
                Property::Texture {
                    name,
                    dim,
                    optional,
                    ..
                } => Field::new(
                    if *dim == Dim::D2 {
                        "#[texture]".to_string()
                    } else {
                        format!("#[texture(dim = \"{}\")]", texture_dim(*dim))
                    },
                    name,
                    if *optional {
                        "Option<Handle<Image>>".into()
                    } else {
                        "Handle<Image>".into()
                    },
                    if *optional {
                        "None"
                    } else {
                        "Handle::default()"
                    }
                    .into(),
                ),
                Property::Variant {
                    name,
                    values,
                    default,
                    ..
                } if !values.is_empty() => enum_field(name, values, default),
                Property::Variant {
                    name, ty, default, ..
                } => Field::new(
                    "#[variant]".into(),
                    name,
                    rust_ty(*ty),
                    rust_lit(default, *ty),
                ),
                Property::Instance {
                    name, ty, default, ..
                } => {
                    let mut f = Field::new(
                        "#[instance]".into(),
                        name,
                        rust_ty(*ty),
                        rust_lit(default, *ty),
                    );
                    f.comment =
                        Some("Per entity (the generated `<Type>Instance` component)".into());
                    f
                }
                Property::Curve { name, ty, .. } => {
                    let (t, one) = match ty {
                        Ty::Vec(2, _) => ("Vec2", "Vec2::ONE"),
                        Ty::Vec(3, _) => ("Vec3", "Vec3::ONE"),
                        _ => ("f32", "1.0"),
                    };
                    Field::new(
                        "#[curve]".into(),
                        name,
                        format!("ParticleCurve<{t}>"),
                        format!("ParticleCurve::keys([(0.0, {one}), (1.0, {one})])"),
                    )
                }
                Property::Gradient { name, .. } => Field::new(
                    "#[gradient]".into(),
                    name,
                    "ParticleGradient".into(),
                    "ParticleGradient::keys([(0.0, LinearRgba::WHITE), (1.0, LinearRgba::WHITE)])"
                        .into(),
                ),
                // Not a field: `#[material(globals(..))]`.
                Property::Global { .. } => return None,
            })
        })
        .collect()
}

/// The `#[material(..)]` arguments the settings need (what the derive defaults to is left out).
fn material_args(g: &Graph, shader: &str, name: &str, ident: &str) -> Vec<String> {
    let s = &g.settings;
    let d = Settings::default();
    let mut a = vec![format!("shader = \"{shader}\"")];
    if snake_case(ident) != name {
        a.push(format!("name = \"{name}\""));
    }
    let model = match &s.model {
        Model::Lit => None,
        Model::Unlit => Some("Unlit"),
        Model::Toon => Some("Toon"),
        Model::Foliage => Some("Foliage"),
        Model::Cloth => Some("Cloth"),
        // The graph's `light()` and `ambient()` are in the module: the template calls them.
        Model::Custom | Model::Graph(_) => Some("Custom"),
    };
    if let Some(m) = model {
        a.push(format!("model = {m}"));
    }
    match s.blend {
        Blend::Opaque => {}
        Blend::Masked(c) => a.push(format!("blend = Masked({})", write_f32(c))),
        Blend::AlphaBlend => a.push("blend = AlphaBlend".into()),
        Blend::Premultiplied => a.push("blend = Premultiplied".into()),
        Blend::Additive => a.push("blend = Additive".into()),
        Blend::Multiply => a.push("blend = Multiply".into()),
        Blend::AlphaToCoverage => a.push("blend = AlphaToCoverage".into()),
    }
    match s.cull {
        Cull::Back => {}
        Cull::Front => a.push("cull = Front".into()),
        Cull::None => a.push("cull = None".into()),
    }
    for (key, v, def) in [
        ("double_sided", s.double_sided, d.double_sided),
        ("fog", s.fog, d.fog),
        ("depth_write", s.depth_write, d.depth_write),
        ("depth_test", s.depth_test, d.depth_test),
        ("prepass", s.prepass, d.prepass),
        ("shadows", s.shadows, d.shadows),
        ("oit", s.oit, d.oit),
        (
            "reads_scene_color",
            s.reads_scene_color,
            d.reads_scene_color,
        ),
    ] {
        if v != def {
            a.push(format!("{key} = {v}"));
        }
    }
    match s.render_method {
        RenderMethod::Auto => {}
        RenderMethod::Forward => a.push("render_method = Forward".into()),
        RenderMethod::Deferred => a.push("render_method = Deferred".into()),
    }
    if s.sort_bias != 0.0 {
        a.push(format!("sort_bias = {}", write_f32(s.sort_bias)));
    }
    let features = s.features.names();
    if !features.is_empty() {
        a.push(format!("features({})", features.join(", ")));
    }
    let globals: Vec<String> = g
        .properties
        .iter()
        .filter_map(|p| match p {
            Property::Global { name, .. } => Some(pascal(name)),
            _ => None,
        })
        .collect();
    if !globals.is_empty() {
        a.push(format!("globals({})", globals.join(", ")));
    }
    a
}

/// The `#[material(..)]` line, wrapped when it is long.
fn attribute(name: &str, args: &[String]) -> String {
    let one = format!("#[{name}({})]", args.join(", "));
    if one.len() <= 100 {
        return one;
    }
    let mut s = format!("#[{name}(\n");
    for a in args {
        s.push_str(&format!("    {a},\n"));
    }
    s.push_str(")]");
    s
}

fn struct_text(derive: &str, attr: String, ident: &str, fields: &[Field]) -> String {
    let mut s = String::new();
    for f in fields {
        if let Some(e) = &f.extra {
            s.push_str(e);
            s.push_str("\n\n");
        }
    }
    s.push_str(&format!("#[derive({derive})]\n{attr}\nstruct {ident} {{\n"));
    for f in fields {
        if let Some(c) = &f.comment {
            s.push_str(&format!("    /// {c}.\n"));
        }
        for a in &f.attrs {
            s.push_str(&format!("    {a}\n"));
        }
        s.push_str(&format!("    {}: {},\n", f.name, f.ty));
    }
    s.push('}');
    s
}

fn new_text(ident: &str, fields: &[Field]) -> String {
    let mut s = format!(
        "impl {ident} {{\n    /// The defaults of the graph.\n    fn new() -> Self {{\n        Self {{\n"
    );
    for f in fields {
        s.push_str(&format!("            {}: {},\n", f.name, f.init));
    }
    s.push_str("        }\n    }\n}");
    s
}

/// `// text` lines, after a bare `//` line.
fn note(out: &mut String, text: &str) {
    out.push_str("//\n");
    for l in text.lines() {
        if l.is_empty() {
            out.push_str("//\n");
        } else {
            out.push_str(&format!("// {l}\n"));
        }
    }
}

fn rust_snippet(g: &Graph, name: &str, shader: &str, path: &str, c: &Compiled) -> String {
    let ident = pascal(name);
    let mut out = format!(
        "// Exported from {path}. This file is yours now; it no longer follows the graph.\n\
         // A snippet, not a file Prism compiles: paste what you need into your project.\n"
    );
    let props = &g.properties;
    match &g.kind {
        Kind::Surface => {
            out.push_str("\nuse bevy::prelude::*;\nuse bevy_prism::prelude::*;\n\n");
            let fields = fields_of(props);
            let args = material_args(g, shader, name, &ident);
            // `light: Wesl(..)` forwards to a hand-written module: it is part of the shader.
            if let Some(LightRef::Wesl(w)) = &g.settings.light {
                out.push_str(&format!(
                    "// The material's `light()` forwards to `{w}`: keep that file next to the shader.\n\n"
                ));
            }
            out.push_str(&struct_text(
                "SurfaceMaterial, Asset, TypePath, Clone",
                attribute("material", &args),
                &ident,
                &fields,
            ));
            out.push_str("\n\n");
            out.push_str(&new_text(&ident, &fields));
            out.push_str(&globals_note(props));
            out.push_str(&format!(
                "\n\n// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):\napp.add_surface_material::<{ident}>();\n"
            ));
            out.push_str(&texture_note(props));
        }
        Kind::Post => {
            out.push_str("\nuse bevy::prelude::*;\nuse bevy_prism::prelude::*;\n");
            let fields = fields_of(props);
            let mut args = vec![format!("shader = \"{shader}\"")];
            if snake_case(&ident) != name {
                args.push(format!("name = \"{name}\""));
            }
            args.push("stage = AfterTonemap".into());
            let reads: Vec<&str> = c
                .requirements
                .iter()
                .filter_map(|r| match r {
                    Requirement::Reads(r) => Some(r.as_str()),
                    Requirement::Feature(_) => None,
                })
                .collect();
            if !reads.is_empty() {
                args.push(format!("reads({})", reads.join(", ")));
            }
            note(
                &mut out,
                "`stage` is the host's choice (`AfterTonemap` is the usual one): the graph only writes `post()`.",
            );
            out.push('\n');
            out.push_str(&struct_text(
                "PostProcessMaterial, Component, Clone, Debug",
                attribute("post", &args),
                &ident,
                &fields,
            ));
            out.push_str("\n\n");
            out.push_str(&new_text(&ident, &fields));
            out.push_str(&format!(
                "\n\n// In your app:\napp.add_post_process_material::<{ident}>();\n"
            ));
            out.push_str(&texture_note(props));
        }
        Kind::Particle { layout, .. } => {
            out.push_str(
                "\nuse bevy::prelude::*;\nuse bevy_prism::particles::{ParticleCurve, ParticleGradient};\nuse bevy_prism::prelude::*;\n",
            );
            let fields = fields_of(props);
            let mut args = vec![format!("shader = \"{shader}\"")];
            if snake_case(&ident) != name {
                args.push(format!("name = \"{name}\""));
            }
            if layout.is_some()
                && let Some((_, s)) = g.kind.particle_layout()
            {
                args.push(format!("layout = {s}"));
            }
            args.push("capacity = 8192".into());
            note(
                &mut out,
                "`capacity` is the host's choice: the graph only writes `spawn()` and `update()`.",
            );
            out.push('\n');
            out.push_str(&struct_text(
                "ParticleModule, Asset, TypePath, Clone",
                attribute("particles", &args),
                &ident,
                &fields,
            ));
            out.push_str("\n\n");
            out.push_str(&new_text(&ident, &fields));
            out.push_str(&format!(
                "\n\n// In your app:\napp.add_particle_module::<{ident}>();\n"
            ));
            out.push_str(&texture_note(props));
        }
        Kind::Light => {
            note(
                &mut out,
                "A `Light` graph is not a material: the file holds `light()` (and `ambient()`) of the\n\
                 `light@1` contract, reading the params of the material that uses it. Paste them into the\n\
                 user module of a material whose derive says `model = Custom`, and give that material\n\
                 the fields below.",
            );
            out.push_str(&format!(
                "// (The functions read `prism_generated::{name}`: rename it to the material's module.)\n\n"
            ));
            for f in fields_of(props) {
                for a in &f.attrs {
                    out.push_str(&format!("//     {a}\n"));
                }
                out.push_str(&format!("//     {}: {},\n", f.name, f.ty));
            }
            out.push_str(
                "//\n//     #[material(shader = \"your_material.wesl\", model = Custom)]\n",
            );
        }
        Kind::Subgraph { .. } => {
            note(
                &mut out,
                &format!(
                    "A `Subgraph` is a pure WESL function: no derive, nothing to register. Import it from the\n\
                     user module of any material or post effect:\n\n\
                     \x20   import package::{}::{{{}}};\n\n\
                     (\"Publish as node\" writes the same function with `@node`, so the palette lists it.)",
                    shader.trim_end_matches(".wesl").replace('/', "::"),
                    declared_names(&c.wesl).join(", ")
                ),
            );
        }
    }
    out
}

/// The names a module declares with `fn` or `struct`, in source order.
fn declared_names(wesl: &str) -> Vec<String> {
    let mut v = Vec::new();
    for l in wesl.lines() {
        for kw in ["fn ", "struct "] {
            if let Some(rest) = l.strip_prefix(kw) {
                let n: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !n.is_empty() {
                    v.push(n);
                }
            }
        }
    }
    v
}

fn globals_note(props: &[Property]) -> String {
    let mut s = String::new();
    for p in props {
        if let Property::Global { name, fields, .. } = p {
            let list: Vec<String> = fields
                .iter()
                .map(|(n, t)| format!("{n}: {}", t.wgsl()))
                .collect();
            s.push_str(&format!(
                "\n// `globals({})`: your `MaterialGlobals` struct whose NAME is `{name}`; the graph reads {}.",
                pascal(name),
                list.join(", ")
            ));
        }
    }
    s
}

/// What the graph does not know about a texture.
fn texture_note(props: &[Property]) -> &'static str {
    if props.iter().any(|p| matches!(p, Property::Texture { .. })) {
        "\n// A texture's loading settings (`normal_map`, `srgb`) are not part of the graph: add them to its\n// `#[texture(..)]` attribute where the image needs them.\n"
    } else {
        ""
    }
}

// ---- Publish as node -------------------------------------------------------------------------

/// "Publish as node" (§3.3): the subgraph `graph` as one WESL module whose function carries
/// `/// @node(..)`, so a scan of the project's library roots lists it in the palette and a
/// hand-written module can call it.
///
/// The text is the subgraph's own compile (the same function a material gets) with the
/// annotations on top: the title and category, `@out(..)` for a single named output, and
/// `@stage(fragment)` when the body samples with derivatives or calls a fragment-only function.
/// A subgraph input has no default (an unconnected input of the node is an error), so no
/// `@param` is written.
pub fn publish_node(
    graph: &Graph,
    library: &NodeLibrary,
    options: &ExportOptions,
) -> Result<Published, Vec<GraphDiagnostic>> {
    let Kind::Subgraph { outputs, .. } = &graph.kind else {
        return Err(vec![GraphDiagnostic::error(
            code::SUBGRAPH,
            format!(
                "only a `Subgraph` can be published as a node, and `{}` is a `{}` graph",
                graph.name,
                graph.kind.name()
            ),
        )]);
    };
    let g = named(graph, options.name.as_deref(), &options.path);
    let compiled = compile_export(&g, library, options);
    if !compiled.ok() {
        return Err(compiled.diagnostics);
    }
    let text = &compiled.wesl;
    // The function is the last declaration of the module (its struct and the callees come first).
    let function = declared_names(text)
        .into_iter()
        .last()
        .unwrap_or_else(|| g.name.clone());
    let fn_line = format!("fn {function}(");
    let mut wesl = String::new();
    let mut placed = false;
    for line in text.lines() {
        if line.starts_with("// Exported from") {
            wesl.push_str(&format!(
                "// Published from {}. This file is yours now; it no longer follows the graph.\n",
                options.path
            ));
            continue;
        }
        if !placed && line.starts_with(&fn_line) {
            placed = true;
            for a in annotations(&g, outputs, library, text) {
                wesl.push_str(&a);
                wesl.push('\n');
            }
        }
        wesl.push_str(line);
        wesl.push('\n');
    }
    Ok(Published {
        file: format!("{function}.wesl"),
        function,
        wesl,
        diagnostics: compiled.diagnostics,
    })
}

fn annotations(g: &Graph, outputs: &[SubPort], library: &NodeLibrary, text: &str) -> Vec<String> {
    let title = crate::title_case(&g.name);
    let mut a = vec![
        format!("/// {title}: published from the `{}` subgraph.", g.name),
        format!("/// @node(category = \"Subgraphs\", name = \"{title}\")"),
    ];
    if let [only] = outputs
        && only.name != "out"
    {
        a.push(format!("/// @out({})", only.name));
    }
    if needs_fragment(text, library) {
        a.push(format!("/// @stage({})", StageReq::Fragment.name()));
    }
    a
}

/// `true` if the module's text samples with derivatives or calls a fragment-only function.
fn needs_fragment(text: &str, library: &NodeLibrary) -> bool {
    let body: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("//") && !l.starts_with("import "))
        .collect::<Vec<_>>()
        .join("\n");
    if ["textureSample(", "dpdx(", "dpdy(", "fwidth("]
        .iter()
        .any(|p| body.contains(p))
    {
        return true;
    }
    library
        .iter()
        .filter(|s| s.stage == StageReq::Fragment)
        .filter_map(|s| s.path.rsplit("::").next())
        .any(|f| body.contains(&format!("{f}(")))
}
