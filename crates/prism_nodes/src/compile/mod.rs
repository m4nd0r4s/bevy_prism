//! The compiler (proposal §3.1): `compile(graph, library, options)` is a pure function from a
//! [`Graph`] to the text of a `surface@1` user module, with a source map and diagnostics.
//!
//! The passes, in the order they run:
//!
//! 1. **Resolve**: library nodes by WESL path, subgraphs and the shared light graph through the
//!    [`GraphStore`], property names against the layout.
//! 2. **Structure**: duplicate ids, missing nodes and ports, the output nodes, wire cycles.
//! 3. **Types**: infers the polymorphic `T`, inserts the implicit conversions and rejects the
//!    rest. Every `graph::type` error comes from here (`ir`).
//! 4. **Stages**: what the fragment and the vertex chain can read; the only wire from one to the
//!    other is a `Varying` (`emit::check_stages`).
//! 5. **Common subexpressions** (before the conditions, because they change the uses) and
//!    **dead nodes**: what the outputs do not reach is not emitted (`emit::canonicalize`).
//! 6. **Static conditions**: each node lives in the deepest `@if` block that holds all its uses.
//! 7. **Schedule**: post-order from the output ports in the declaration order of the ports.
//! 8. **Inlining**: single-use arithmetic is inlined; labeled, shared and call nodes are bound.
//! 9. **Emit**: imports, `Varyings`, `vertex()`, `surface()`; fused blocks.
//! 10. **Source map**: each generated line remembers the node and port it came from.
//!
//! A compile is one main unit (`surface()`, `vertex()` and, with `model: Graph`, `light()` and
//! `ambient()`), the shared light graph's unit when `model: Graph("path")` names one, and a unit
//! per distinct subgraph the live nodes call, each of which becomes a function of the module.
//!
//! Deterministic by construction: nothing iterates a `HashMap`, names come from labels and ops
//! (never ids), and position, comments and groups never enter the text.

mod cond;
mod emit;
mod fix;
mod ir;
mod names;
mod stage;
mod unit;

pub use cond::Cond;
pub use fix::{FixError, enum_flag, node_types, route_through_custom, shader_def_name, type_check};

use std::collections::BTreeSet;

use crate::contract::MAX_VARYINGS;
use crate::diag::{GraphDiagnostic, code, did_you_mean};
use crate::library::{NodeLibrary, Requirement};
use crate::model::*;
use crate::store::{GraphStore, LightModule};
use crate::ty::Ty;
use emit::{ChainKind, Gen, Root, RootShape, Shared};
use ir::Lights;
use unit::{Ctx, Prepared, Registry, SubUnit, prepare};

/// What to compile for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Target {
    /// `bevy_prism::surface@1`.
    #[default]
    Surface1,
}

/// Why the text is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mode {
    /// The shader the loader hands to the pipeline (the header says to edit the graph).
    #[default]
    Live,
    /// "Convert to code": the same text with an `Exported from ..` header.
    Export,
    /// The thumbnail of one node of a `light()` or `ambient()` chain (§3.5, §4.2): the module's
    /// `surface()` stores the node's value in `emissive` (for an `Unlit` material), after
    /// synthesising what the chain would receive: `l` is **one fixed directional light** with the
    /// sphere's normal, `a` the same normal with no occlusion, `s` the graph's own surface (or
    /// `default_surface()` for a `kind: Light` graph). The graph's `light()` and `ambient()` are
    /// not written. The value is shown as `f32` (gray), `vec2` (`rg`), `vec3` or `vec4` (`rgb`);
    /// any other type has no preview. The node is named by its id.
    Preview(String),
}

/// Options of [`compile`].
#[derive(Clone, Debug, Default)]
pub struct CompileOptions {
    /// The asset path of the graph (`materials/moss_stone.pgraph`), for the header.
    pub path: String,
    /// The contract to write.
    pub target: Target,
    /// Live or exported text.
    pub mode: Mode,
    /// The subgraphs, the shared light graph and the light module the graph names (read by the
    /// loader; see [`GraphStore`]).
    pub store: GraphStore,
}

/// A byte range of one generated line (1-based columns, end exclusive) that came from a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// First column.
    pub start: u32,
    /// One past the last column.
    pub end: u32,
    /// The node.
    pub node: String,
    /// The port, when the span is one input of an output node.
    pub port: Option<String>,
}

/// Generated line to the nodes that wrote it. The first span of a line is the whole statement's
/// owner, the others are the nodes inlined into it, outermost first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceMap {
    /// Index `line - 1`.
    pub lines: Vec<Vec<Span>>,
}

impl SourceMap {
    /// The innermost node at `line:col` (the statement's owner when `col` is unknown or outside
    /// every inlined span).
    pub fn lookup(&self, line: u32, col: Option<u32>) -> Option<(String, Option<String>)> {
        let spans = self.lines.get(line.checked_sub(1)? as usize)?;
        let owner = spans.first()?;
        if let Some(c) = col
            && let Some(s) = spans[1..].iter().rev().find(|s| s.start <= c && c < s.end)
        {
            return Some((s.node.clone(), s.port.clone()));
        }
        Some((owner.node.clone(), owner.port.clone()))
    }
}

/// The layout a graph that owns its material defines (§2.9): its properties, in declaration
/// order. A graph with a host has none.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphLayout {
    /// `prism_generated::<name>`.
    pub name: String,
    /// The properties.
    pub properties: Vec<Property>,
}

/// The result of compiling a graph.
#[derive(Clone, Debug)]
pub struct Compiled {
    /// The user module (empty when there are errors).
    pub wesl: String,
    /// Hash of `wesl`: an equal key replaces no shader.
    pub key: u64,
    /// Generated line to node.
    pub source_map: SourceMap,
    /// The layout (`None` with a host).
    pub layout: Option<GraphLayout>,
    /// What the contract must provide (`reads(depth)`, ..).
    pub requirements: Vec<Requirement>,
    /// Errors and warnings.
    pub diagnostics: Vec<GraphDiagnostic>,
}

impl Compiled {
    /// `true` if there is no error (warnings do not count).
    pub fn ok(&self) -> bool {
        !self.diagnostics.iter().any(GraphDiagnostic::is_error)
    }

    /// The errors.
    pub fn errors(&self) -> impl Iterator<Item = &GraphDiagnostic> {
        self.diagnostics.iter().filter(|d| d.is_error())
    }
}

/// FNV-1a, 64 bits (stable across runs and platforms, unlike `DefaultHasher`).
pub fn text_key(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn failed(mut diagnostics: Vec<GraphDiagnostic>, layout: Option<GraphLayout>) -> Compiled {
    diagnostics.sort_by_key(|d| (d.line, d.col));
    Compiled {
        wesl: String::new(),
        key: 0,
        source_map: SourceMap::default(),
        layout,
        requirements: Vec::new(),
        diagnostics,
    }
}

/// The properties of the layout a graph defines: its own, and, with `model: Graph("path")`, the
/// shared light graph's after them (§3.5: "a material that uses it gets them merged into its
/// layout"). A name both declare is an error that names both files. `path` is the file `graph`
/// was read from (for the message).
///
/// A light graph the store does not hold is left for [`compile`] to report.
pub fn layout_properties(
    graph: &Graph,
    store: &GraphStore,
    path: &str,
) -> Result<Vec<Property>, Box<GraphDiagnostic>> {
    let mut props = graph.properties.clone();
    let Model::Graph(Some(light)) = &graph.settings.model else {
        return Ok(props);
    };
    let Some(l) = store.get(light).filter(|g| matches!(g.kind, Kind::Light)) else {
        return Ok(props);
    };
    for lp in &l.properties {
        if let Some(own) = graph.properties.iter().find(|p| p.name() == lp.name()) {
            let here = if path.is_empty() { "this graph" } else { path };
            return Err(Box::new(GraphDiagnostic::error(
                code::PROPERTY,
                format!(
                    "the property `{}` is declared by `{here}` and by the light graph `{light}`",
                    lp.name()
                ),
            )
            .at(own.src())
            .help("the light graph's properties join the material's layout: rename one of them")));
        }
        props.push(lp.clone());
    }
    Ok(props)
}

/// Checks that need no node: the header, the settings and the properties.
fn check_header(g: &Graph, diags: &mut Vec<GraphDiagnostic>) {
    if g.version != CURRENT_VERSION {
        diags.push(GraphDiagnostic::error(
            code::VERSION,
            format!(
                "the graph is format version {}; the compiler reads version {CURRENT_VERSION}",
                g.version
            ),
        ));
    }
    if matches!(g.kind, Kind::Post | Kind::Particle) {
        diags.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!("`kind: {}` is not compiled yet", g.kind.name()),
            )
            .help("`kind: Surface`, `Light` and `Subgraph` compile today; post and particle kinds arrive with session G8"),
        );
    } else if g.contract != g.kind.default_contract() {
        diags.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!(
                    "`contract: \"{}\"` is not a target of this compiler",
                    g.contract
                ),
            )
            .help(format!(
                "this Prism compiles `\"{}\"` for a `kind: {}` graph",
                g.kind.default_contract(),
                g.kind.name()
            )),
        );
    }
    // A feature port with its feature off: the value would be ignored (`s.transmission` without
    // `features(transmission)` is silently ignored by the pipeline). A host decides its own.
    if matches!(g.kind, Kind::Surface) && g.host.is_none() {
        for n in g.nodes.iter().filter(|n| matches!(n.op, Op::SurfaceOutput)) {
            for port in &n.inputs.0 {
                let Some(feature) = Features::for_port(&port.name) else {
                    continue;
                };
                if g.settings.features.has(feature) {
                    continue;
                }
                diags.push(
                    GraphDiagnostic::warning(
                        code::CONTRACT,
                        format!(
                            "`{}` is connected, but the material does not turn on the feature `{feature}`: the value is ignored",
                            port.name
                        ),
                    )
                    .on_port(&n.id, &port.name, n.src, Some(port.src))
                    .help(format!("add `features: [{feature}]` to `settings`")),
                );
            }
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for p in &g.properties {
        let name = p.name();
        if !names::is_ident(name) {
            diags.push(
                GraphDiagnostic::error(
                    code::PROPERTY,
                    format!("the property name `{name}` is not a WESL identifier"),
                )
                .at(p.src())
                .help("use snake_case: letters, digits and `_`, not starting with a digit"),
            );
        }
        if !seen.insert(name) {
            diags.push(
                GraphDiagnostic::error(code::PROPERTY, format!("`{name}` is declared twice"))
                    .at(p.src()),
            );
        }
    }
}

/// Compiles `graph` to the text of a user module (§3.1): `surface()` and `vertex()` for
/// `kind: Surface` (with `light()` and `ambient()` when `settings.model` is `Graph`, or forwarding
/// wrappers when it is `Custom`), `light()` and `ambient()` for `kind: Light`, one function for
/// `kind: Subgraph`.
///
/// A `Call` that names a function by its earlier name (the sidecar's `renamed_from`) is compiled
/// as the new one, and a warning on the node says so: the graph is migrated in memory and the
/// next save writes the new path. A `Call` of a deprecated function (`@node(deprecated = ..)`)
/// gets a warning that says why.
pub fn compile(graph: &Graph, library: &NodeLibrary, options: &CompileOptions) -> Compiled {
    // A graph with no `name` is named after its file (`materials/moss_stone.pgraph` is
    // `moss_stone`), and an enum switch becomes nested static switches, before anything else
    // reads the graph.
    let named;
    let graph = if graph.name.is_empty() {
        named = Graph {
            name: default_name(&options.path),
            ..graph.clone()
        };
        &named
    } else {
        graph
    };
    let desugared;
    let graph = match fix::desugar_enum_switches(graph) {
        Ok(Some(g)) => {
            desugared = g;
            &desugared
        }
        Ok(None) => graph,
        Err(diags) => return failed(diags, None),
    };
    let Some((migrated, renames)) = library.migrate(graph) else {
        return compile_graph(graph, library, options);
    };
    let mut c = compile_graph(&migrated, library, options);
    for r in renames {
        let src = graph.node(&r.node).map(|n| n.src).unwrap_or_default();
        c.diagnostics.push(
            GraphDiagnostic::warning(
                code::NODE,
                format!("`{}` was renamed to `{}`", r.from, r.to),
            )
            .on_node(&r.node, src)
            .help("the graph was migrated in memory: save it to write the new path"),
        );
    }
    c.diagnostics.sort_by_key(|d| (d.line, d.col));
    c
}

/// The graph with its `StaticSwitchEnum` nodes turned into nested `StaticSwitch`es (what the
/// compiler reads), or `None` if it has none or one is wrong.
pub fn desugared(graph: &Graph) -> Option<Graph> {
    fix::desugar_enum_switches(graph).ok().flatten()
}

/// The name a graph without one gets: its file stem (`materials/moss_stone.pgraph` is
/// `moss_stone`), made a WESL identifier.
pub fn default_name(path: &str) -> String {
    let stem = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .split('.')
        .next()
        .unwrap_or("graph");
    let mut name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, '_');
    }
    name
}

/// Where the graph's `light()` and `ambient()` come from.
enum LightPlan<'a> {
    /// None are written.
    Off,
    /// The graph's own chains (`model: Graph`, or a `kind: Light` graph).
    Own,
    /// A shared light graph (`model: Graph("path")`).
    Shared(&'a str, &'a Graph),
    /// Wrappers that forward to a hand-written module (`model: Custom`).
    Forward(&'a LightModule),
}

fn model_name(m: &Model) -> &'static str {
    match m {
        Model::Lit => "Lit",
        Model::Unlit => "Unlit",
        Model::Toon => "Toon",
        Model::Foliage => "Foliage",
        Model::Cloth => "Cloth",
        Model::Custom => "Custom",
        Model::Graph(_) => "Graph",
    }
}

/// Reads `settings.model` and `settings.light` against the store. `None` when the model cannot
/// be honoured (the errors are in `diags`).
fn light_plan<'a>(
    g: &'a Graph,
    store: &'a GraphStore,
    diags: &mut Vec<GraphDiagnostic>,
) -> Option<LightPlan<'a>> {
    match g.kind {
        Kind::Light => return Some(LightPlan::Own),
        Kind::Surface => {}
        _ => return Some(LightPlan::Off),
    }
    let s = &g.settings;
    match &s.model {
        Model::Graph(None) => Some(LightPlan::Own),
        Model::Graph(Some(path)) => match store.get(path) {
            Some(l) if matches!(l.kind, Kind::Light) => Some(LightPlan::Shared(path, l)),
            Some(l) => {
                diags.push(
                    GraphDiagnostic::error(
                        code::CONTRACT,
                        format!(
                            "`model: Graph(\"{path}\")` names a `kind: {}` graph, not a light graph",
                            l.kind.name()
                        ),
                    )
                    .help("a light graph has `kind: Light` and ends in `LightOutput`"),
                );
                None
            }
            None => {
                let known: Vec<&str> = store.graphs().map(|(p, _)| p).collect();
                let mut help = String::new();
                if let Some(h) = did_you_mean(path, known.iter().copied()) {
                    help = format!("did you mean `{h}`? ");
                }
                help.push_str("the light graph is a `.pgraph` path relative to the asset root, read by the loader");
                diags.push(
                    GraphDiagnostic::error(
                        code::CONTRACT,
                        format!("the light graph `{path}` was not found"),
                    )
                    .help(help),
                );
                None
            }
        },
        Model::Custom => match &s.light {
            Some(LightRef::Wesl(path)) => match store.light_module(path) {
                Some(m) if m.has_light => Some(LightPlan::Forward(m)),
                Some(_) => {
                    diags.push(
                        GraphDiagnostic::error(
                            code::CONTRACT,
                            format!("`{path}` does not declare `fn light(l: LightInput, s: Surface) -> vec3<f32>`"),
                        )
                        .help("`model: Custom` forwards to the `light()` of that module (and to its `ambient()` when it has one): declare it with exactly the `light@1` signature"),
                    );
                    None
                }
                None => {
                    diags.push(
                        GraphDiagnostic::error(
                            code::CONTRACT,
                            format!("the light module `{path}` was not found"),
                        )
                        .help("`light: Wesl(\"path\")` is a `.wesl` path relative to the asset root, read by the loader"),
                    );
                    None
                }
            },
            None => {
                diags.push(
                    GraphDiagnostic::error(
                        code::CONTRACT,
                        "`model: Custom` needs the module to forward to: `light: Wesl(\"materials/my_light.wesl\")`",
                    )
                    .help("or write `light()` as nodes with `model: Graph`"),
                );
                None
            }
        },
        other => {
            if s.light.is_some() {
                diags.push(
                    GraphDiagnostic::warning(
                        code::CONTRACT,
                        format!(
                            "`light: Wesl(..)` is ignored: `settings.model` is `{}`",
                            model_name(other)
                        ),
                    )
                    .help("set `model: Custom` to forward to a hand-written `light()`"),
                );
            }
            Some(LightPlan::Off)
        }
    }
}

fn lights_of(g: &Graph) -> Lights {
    match (&g.kind, &g.settings.model) {
        (Kind::Light, _) => Lights::Own,
        (Kind::Surface, Model::Graph(None)) => Lights::Own,
        (Kind::Surface, Model::Graph(Some(p))) => Lights::Shared(p.clone()),
        (_, m) => Lights::Off(model_name(m).to_string()),
    }
}

type Lines = Vec<(String, Vec<Span>)>;

/// The same lines with every span's node id rewritten by `f` (the nodes of another file).
fn retag(lines: Lines, f: impl Fn(&str) -> String) -> Lines {
    lines
        .into_iter()
        .map(|(l, spans)| {
            let spans = spans
                .into_iter()
                .map(|s| Span {
                    node: f(&s.node),
                    ..s
                })
                .collect();
            (l, spans)
        })
        .collect()
}

/// `fn light(..)`, from the `LightOutput` of `p`.
fn light_fn(p: &Prepared<'_>, shared: &mut Shared, module: &str) -> Lines {
    let Some(l) = p.light else {
        return Vec::new();
    };
    let mut out: Lines = vec![(
        "fn light(l: LightInput, s: Surface) -> vec3<f32> {".into(),
        Vec::new(),
    )];
    out.extend(chain_with_return(p, shared, module, ChainKind::Light, l));
    out.push(("}".into(), Vec::new()));
    out
}

/// `fn ambient(..)`, from the `AmbientOutput` of `p`.
fn ambient_fn(p: &Prepared<'_>, shared: &mut Shared, module: &str) -> Lines {
    let Some(a) = p.ambient else {
        return Vec::new();
    };
    let mut out: Lines = vec![(
        "fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {".into(),
        Vec::new(),
    )];
    out.extend(chain_with_return(p, shared, module, ChainKind::Ambient, a));
    out.push(("}".into(), Vec::new()));
    out
}

/// The body of a light or ambient function: the chain, and `return radiance;` (black when the
/// output node's `radiance` is not connected).
fn chain_with_return(
    p: &Prepared<'_>,
    shared: &mut Shared,
    module: &str,
    kind: ChainKind,
    output: usize,
) -> Lines {
    let arg = p.dag.args[output][0].clone();
    if matches!(arg, ir::Arg::None) {
        return vec![("    return vec3<f32>(0.0);".into(), Vec::new())];
    }
    let roots = [Root {
        target: "return".into(),
        arg,
        node: output,
        port: "radiance".into(),
        shape: RootShape::Keep,
    }];
    Gen::new(&p.ir, &p.dag, module, shared, kind).body(&roots)
}

/// The function of a subgraph, with its `<Name>Out` struct when it has two outputs or more.
fn sub_fn(u: &SubUnit<'_>, shared: &mut Shared, module: &str) -> Lines {
    let p = &u.prep;
    let mut out: Lines = Vec::new();
    if let Some(sname) = &u.out_struct {
        out.push((format!("struct {sname} {{"), Vec::new()));
        for (n, t) in &u.outputs {
            out.push((format!("    {n}: {},", t.wgsl()), Vec::new()));
        }
        out.push(("}".into(), Vec::new()));
        out.push((String::new(), Vec::new()));
    }
    let mut params: Vec<String> = Vec::new();
    let mut reserved: Vec<String> = vec!["o".into()];
    for (n, t) in &u.inputs {
        params.push(format!("{n}: {}", t.wgsl()));
        reserved.push(n.clone());
        if t.is_texture() {
            params.push(format!("{n}_sampler: sampler"));
            reserved.push(format!("{n}_sampler"));
        }
    }
    let ret = match &u.out_struct {
        Some(s) => s.clone(),
        None => u.outputs[0].1.wgsl(),
    };
    out.push((
        format!("fn {}({}) -> {ret} {{", u.name, params.join(", ")),
        Vec::new(),
    ));
    let mut roots = Vec::new();
    for (k, (n, _)) in u.outputs.iter().enumerate() {
        let node = p.sub_outputs[k];
        roots.push(Root {
            target: if u.out_struct.is_some() {
                format!("o.{n}")
            } else {
                "return".into()
            },
            arg: p.dag.args[node][0].clone(),
            node,
            port: "v".into(),
            shape: RootShape::Keep,
        });
    }
    if let Some(s) = &u.out_struct {
        out.push((format!("    var o: {s};"), Vec::new()));
    }
    let body = Gen::new(&p.ir, &p.dag, module, shared, ChainKind::Sub)
        .reserve(reserved)
        .body(&roots);
    out.extend(body);
    if u.out_struct.is_some() {
        out.push(("    return o;".into(), Vec::new()));
    }
    out.push(("}".into(), Vec::new()));
    // A line of the function belongs to the `Subgraph` node that called it.
    let owner = u.caller.clone();
    out.into_iter()
        .map(|(l, _)| {
            let spans = vec![Span {
                start: 1,
                end: u32::MAX,
                node: owner.clone(),
                port: None,
            }];
            (l, spans)
        })
        .collect()
}

/// `true` if a live node reads the module's generated bindings.
fn reads_module(p: &Prepared<'_>) -> bool {
    p.live
        .iter()
        .any(|&i| matches!(p.ir.nodes[i].n.op, Op::Property(_)))
}

/// The preview's fixed light: a directional light from up and to the right of the camera.
const PREVIEW_LIGHT_DIR: &str = "normalize(vec3<f32>(0.5, 0.8, 0.4))";

/// Where the node of a preview sits: its unit, which chain and its index.
fn preview_target<'p, 'a>(
    units: [Option<&'p Prepared<'a>>; 2],
    id: &str,
) -> Result<(&'p Prepared<'a>, ChainKind, usize), Box<GraphDiagnostic>> {
    for p in units.into_iter().flatten() {
        let Some(&i) = p.ir.index.get(id) else {
            continue;
        };
        for (root, kind) in [(p.light, ChainKind::Light), (p.ambient, ChainKind::Ambient)] {
            if let Some(r) = root
                && p.ir.post_order(&[r], false).contains(&i)
            {
                return Ok((p, kind, i));
            }
        }
    }
    Err(Box::new(GraphDiagnostic::error(
        code::STRUCTURE,
        format!("the node `{id}` is not in a `light()` or `ambient()` chain: there is nothing to preview"),
    )
    .help("a preview shows a node that `LightOutput` or `AmbientOutput` reads (a surface node has its own thumbnail)")))
}

/// The type of what an `arg` carries.
fn arg_ty(p: &Prepared<'_>, a: &ir::Arg) -> Option<Ty> {
    match a {
        ir::Arg::Wire { src, out, .. } => p.ir.nodes[*src].outs.get(*out).map(|o| o.ty),
        ir::Arg::Lit { lit, .. } => Some(lit.ty()),
        ir::Arg::None => None,
    }
}

/// The statements of a preview: the synthesised input and `s.emissive = <the node's value>;`.
fn preview_lines(
    p: &Prepared<'_>,
    kind: ChainKind,
    idx: usize,
    shared: &mut Shared,
    module: &str,
    taken: Vec<String>,
) -> Result<Lines, Box<GraphDiagnostic>> {
    let node = p.dag.canon[idx];
    let default_out = p.ir.nodes[node].default_out.unwrap_or(0);
    let mut arg = ir::Arg::Wire {
        src: node,
        out: default_out,
        conv: crate::ty::Conv::NONE,
    };
    if matches!(p.ir.nodes[node].n.op, Op::Reroute) {
        arg = p.dag.args[node][0].clone();
    }
    let id = &p.ir.nodes[idx].n.id;
    let shape = match arg_ty(p, &arg) {
        Some(Ty::Scalar(crate::ty::Scalar::F32)) => RootShape::Splat,
        Some(Ty::Vec(2, crate::ty::Scalar::F32)) => RootShape::PadZ,
        Some(Ty::Vec(3, crate::ty::Scalar::F32)) => RootShape::Keep,
        Some(Ty::Vec(4, crate::ty::Scalar::F32)) | Some(Ty::Color) => RootShape::Xyz,
        other => {
            return Err(Box::new(
                GraphDiagnostic::error(
                    code::TYPE,
                    format!(
                        "the node `{id}` has no preview: its value is {}",
                        other.map_or("not connected".to_string(), |t| format!("a `{}`", t.wgsl()))
                    ),
                )
                .help("a preview shows an `f32`, a `vec2<f32>`, a `vec3<f32>` or a `vec4<f32>`"),
            ));
        }
    };
    let mut out: Lines = Vec::new();
    let mut put = |s: &str| out.push((s.to_string(), Vec::new()));
    put(&format!(
        "    // Preview of node `{id}`: one fixed directional light and the sphere's normal."
    ));
    match kind {
        ChainKind::Ambient => {
            put("    var a: AmbientInput;");
            put("    a.N = normalize(in.world_normal);");
            put("    a.V = in.view_dir;");
            put("    a.world_position = in.world_position;");
            put("    a.diffuse_occlusion = vec3<f32>(1.0);");
            put("    a.specular_occlusion = 1.0;");
            put("    a.screen_uv = in.screen_uv;");
        }
        _ => {
            put("    var l: LightInput;");
            put("    l.kind = 0u;");
            put("    l.index = 0u;");
            put(&format!("    l.L = {PREVIEW_LIGHT_DIR};"));
            put("    l.radiance = vec3<f32>(1.0);");
            put("    l.shadow = 1.0;");
            put("    l.N = normalize(in.world_normal);");
            put("    l.V = in.view_dir;");
            put("    l.world_position = in.world_position;");
        }
    }
    let roots = [Root {
        target: "s.emissive".into(),
        arg,
        node: idx,
        port: "out".into(),
        shape,
    }];
    let body = Gen::new(&p.ir, &p.dag, module, shared, kind)
        .reserve(taken)
        .body(&roots);
    out.extend(body);
    Ok(out)
}

fn compile_graph(graph: &Graph, library: &NodeLibrary, options: &CompileOptions) -> Compiled {
    let store = &options.store;
    let cx = Ctx {
        lib: library,
        store,
    };
    let mut diags = Vec::new();
    let props = match layout_properties(graph, store, &options.path) {
        Ok(p) => p,
        Err(d) => {
            diags.push(*d);
            graph.properties.clone()
        }
    };
    let layout = graph.host.is_none().then(|| GraphLayout {
        name: graph.name.clone(),
        properties: props.clone(),
    });
    check_header(graph, &mut diags);
    if diags.iter().any(GraphDiagnostic::is_error) {
        return failed(diags, layout);
    }
    let Some(plan) = light_plan(graph, store, &mut diags) else {
        return failed(diags, layout);
    };

    // The shared light graph reads the material's layout: its properties are merged in.
    let merged: Option<Graph> = match &plan {
        LightPlan::Shared(_, l) => {
            let mut m = (*l).clone();
            m.properties = props.clone();
            m.host = graph.host.clone();
            m.name = graph.module_name().to_string();
            Some(m)
        }
        _ => None,
    };

    let module = graph.module_name().to_string();
    let mut reg = Registry::new(&module);
    let mut chain: Vec<String> = vec![options.path.clone()];

    // 1-6 for every unit.
    let Some(main) = prepare(
        graph,
        cx,
        &lights_of(graph),
        None,
        &mut reg,
        &mut chain,
        &mut diags,
    ) else {
        return failed(diags, layout);
    };
    let light_unit = match (&plan, &merged) {
        (LightPlan::Shared(path, _), Some(m)) => {
            match prepare(
                m,
                cx,
                &Lights::Own,
                Some(path),
                &mut reg,
                &mut chain,
                &mut diags,
            ) {
                Some(u) => Some(u),
                None => return failed(diags, layout),
            }
        }
        _ => None,
    };
    // `kind: Subgraph` compiled on its own: its function is the module.
    let (main, own_sub) = match &graph.kind {
        Kind::Subgraph { inputs, outputs } => {
            let name = reg.fn_name(&graph.name);
            let out_struct =
                (outputs.len() > 1).then(|| reg.type_name(&format!("{}Out", unit::pascal(&name))));
            let u = SubUnit {
                path: options.path.clone(),
                prep: main,
                name,
                out_struct,
                inputs: inputs.iter().map(|p| (p.name.clone(), p.ty)).collect(),
                outputs: outputs.iter().map(|p| (p.name.clone(), p.ty)).collect(),
                caller: String::new(),
            };
            (None, Some(u))
        }
        _ => (Some(main), None),
    };

    // What the module defines is known before anything imports: the subgraph functions.
    let mut shared = Shared::new();
    for u in &reg.units {
        shared.define_function(&u.path, &u.name);
    }
    if let Some(u) = &own_sub {
        shared.define_function(&u.path, &u.name);
    }
    if let Some(m) = &main {
        shared.scan(&m.ir, &m.live);
    }
    if let Some(l) = &light_unit {
        shared.scan(&l.ir, &l.live);
    }
    for u in &reg.units {
        shared.scan(&u.prep.ir, &u.prep.live);
    }
    if let Some(u) = &own_sub {
        shared.scan(&u.prep.ir, &u.prep.live);
    }

    // The chains.
    let mut frag_body = Vec::new();
    let mut frag_names: Vec<String> = Vec::new();
    let mut vert_body = Vec::new();
    let mut has_vertex = false;
    if let Some(m) = &main
        && let Some(surface) = m.surface
    {
        let mut frag_roots = Vec::new();
        for (k, d) in m.ir.nodes[surface].decls.iter().enumerate() {
            if !matches!(m.dag.args[surface][k], ir::Arg::None) {
                frag_roots.push(Root {
                    target: format!("s.{}", d.name),
                    arg: m.dag.args[surface][k].clone(),
                    node: surface,
                    port: d.name.clone(),
                    shape: RootShape::Keep,
                });
            }
        }
        let mut frag_gen = Gen::new(&m.ir, &m.dag, &module, &mut shared, ChainKind::Fragment);
        frag_body = frag_gen.body(&frag_roots);
        frag_names = frag_gen.used_names();

        // The vertex function exists when there is a `VertexOutput` or a live `Varying`.
        has_vertex = m.vertex.is_some() || !shared.varyings.is_empty();
        if has_vertex {
            let mut vroots = Vec::new();
            if let Some(vx) = m.vertex {
                for (k, d) in m.ir.nodes[vx].decls.iter().enumerate() {
                    if !matches!(m.dag.args[vx][k], ir::Arg::None) {
                        vroots.push(Root {
                            target: format!("o.{}", d.name),
                            arg: m.dag.args[vx][k].clone(),
                            node: vx,
                            port: d.name.clone(),
                            shape: RootShape::Keep,
                        });
                    }
                }
            }
            for v in &shared.varyings {
                vroots.push(Root {
                    target: format!("(*v).{}", v.name),
                    arg: m.dag.args[v.node][0].clone(),
                    node: v.node,
                    port: "v".to_string(),
                    shape: RootShape::Keep,
                });
            }
            vert_body =
                Gen::new(&m.ir, &m.dag, &module, &mut shared, ChainKind::Vertex).body(&vroots);
        }
    }
    if shared.varyings.len() > MAX_VARYINGS {
        diags.push(
            GraphDiagnostic::error(
                code::STAGE,
                format!(
                    "the graph has {} varyings; the maximum is {MAX_VARYINGS} (locations 10 to 15)",
                    shared.varyings.len()
                ),
            )
            .help("pack several values into one vector, or compute some of them per fragment"),
        );
        return failed(diags, layout);
    }

    // The light functions: the graph's own chains, the shared graph's, or wrappers. A preview
    // writes none of them.
    let previewing = matches!(options.mode, Mode::Preview(_));
    let (mut light_lines, mut ambient_lines) = (Vec::new(), Vec::new());
    let mut forwards: Option<&LightModule> = None;
    if previewing {
        // `surface()` is all a preview needs.
    } else {
        match &plan {
            LightPlan::Own => {
                if let Some(m) = main.as_ref().filter(|m| m.light.is_some()) {
                    light_lines = light_fn(m, &mut shared, &module);
                    ambient_lines = ambient_fn(m, &mut shared, &module);
                }
            }
            LightPlan::Shared(path, _) => {
                if let Some(l) = &light_unit {
                    let tag = |n: &str| format!("{path}:{n}");
                    light_lines = retag(light_fn(l, &mut shared, &module), tag);
                    ambient_lines = retag(ambient_fn(l, &mut shared, &module), tag);
                }
            }
            LightPlan::Forward(m) => forwards = Some(*m),
            LightPlan::Off => {}
        }
    }
    let mut preview: Option<(Lines, ChainKind)> = None;
    if let Mode::Preview(id) = &options.mode {
        let found = if own_sub.is_some() {
            Err(Box::new(GraphDiagnostic::error(
                code::STRUCTURE,
                "a subgraph has no light chain to preview",
            )))
        } else {
            preview_target([light_unit.as_ref(), main.as_ref()], id)
        };
        let lines = found.and_then(|(p, kind, idx)| {
            preview_lines(p, kind, idx, &mut shared, &module, frag_names.clone()).map(|l| (l, kind))
        });
        match lines {
            Ok(l) => preview = Some(l),
            Err(d) => {
                diags.push(*d);
                return failed(diags, layout);
            }
        }
    }
    let mut sub_lines: Vec<Lines> = Vec::new();
    for u in &reg.units {
        sub_lines.push(sub_fn(u, &mut shared, &module));
    }
    let own_sub_lines = own_sub.as_ref().map(|u| sub_fn(u, &mut shared, &module));

    // Assemble the text and the source map.
    let mut lines: Lines = Vec::new();
    macro_rules! put {
        ($s:expr) => {
            lines.push(($s, Vec::new()))
        };
    }
    let has_light = !light_lines.is_empty() || forwards.is_some();
    let has_ambient = !ambient_lines.is_empty() || forwards.is_some_and(|m| m.has_ambient);
    let contract_name = match graph.kind {
        Kind::Light => "light@1".to_string(),
        Kind::Subgraph { .. } => "subgraph@1".to_string(),
        _ if has_light => format!("{SURFACE_CONTRACT}, light@1"),
        _ => SURFACE_CONTRACT.to_string(),
    };
    put!(match &options.mode {
        Mode::Live => format!(
            "// Generated from {} ({contract_name}). Edit the graph, not this file.",
            options.path
        ),
        Mode::Export => format!(
            "// Exported from {}. This file is yours now; it no longer follows the graph.",
            options.path
        ),
        Mode::Preview(id) => format!(
            "// Preview of node `{id}` of {}: the editor's thumbnail, not the material.",
            options.path
        ),
    });
    let world_normals =
        graph.settings.normal_space == NormalSpace::World && matches!(graph.kind, Kind::Surface);
    // A preview of a light graph has no `surface()` of its own: it gets the default one.
    let synth_surface = preview.is_some() && matches!(graph.kind, Kind::Light);
    match graph.kind {
        Kind::Light if synth_surface => put!(
            "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};".to_string()
        ),
        Kind::Surface => {
            let mut contract = vec!["SurfaceInput", "Surface", "default_surface"];
            if has_vertex {
                contract.extend(["VertexInput", "VertexOut", "default_vertex"]);
            }
            if shared.uses_world_position {
                contract.push("local_to_world");
            }
            if shared.uses_world_normal {
                contract.push("local_to_world_normal");
            }
            if world_normals {
                contract.push("NORMAL_SPACE_WORLD");
            }
            put!(format!(
                "import bevy_prism::surface::{{{}}};",
                contract.join(", ")
            ));
        }
        Kind::Light => put!("import bevy_prism::surface::{Surface};".to_string()),
        _ => {}
    }
    let preview_kind = preview.as_ref().map(|(_, k)| *k);
    let mut types: Vec<&str> = Vec::new();
    if has_light || preview_kind == Some(ChainKind::Light) {
        types.push("LightInput");
    }
    if has_ambient || preview_kind == Some(ChainKind::Ambient) {
        types.push("AmbientInput");
    }
    if !types.is_empty() {
        put!(format!(
            "import bevy_prism::light::{{{}}};",
            types.join(", ")
        ));
    }
    for (m, fns) in &shared.calls {
        let list: Vec<String> = fns
            .iter()
            .map(|(f, a)| match a {
                Some(a) => format!("{f} as {a}"),
                None => f.clone(),
            })
            .collect();
        if list.len() == 1 {
            put!(format!("import {m}::{};", list[0]));
        } else {
            put!(format!("import {m}::{{{}}};", list.join(", ")));
        }
    }
    for g in &shared.globals {
        put!(format!("import bevy_prism::globals::{g}::{g};"));
    }
    let imports_module = match graph.kind {
        Kind::Surface => true,
        _ => {
            main.as_ref().is_some_and(reads_module) || light_unit.as_ref().is_some_and(reads_module)
        }
    };
    if imports_module {
        put!(format!("import prism_generated::{module};"));
    }
    if let Some(m) = forwards {
        put!(format!("import {};", m.module));
    }
    put!(String::new());
    for l in sub_lines {
        lines.extend(l);
        put!(String::new());
    }
    if let Some(l) = own_sub_lines {
        lines.extend(l);
    }
    if main.as_ref().is_some_and(|m| m.surface.is_some()) {
        let varyings = !shared.varyings.is_empty();
        if varyings {
            put!("struct Varyings {".into());
            for v in &shared.varyings {
                put!(format!("    {}: {},", v.name, v.ty.wgsl()));
            }
            put!("}".into());
            put!(String::new());
        }
        if has_vertex {
            put!(if varyings {
                "fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {".into()
            } else {
                "fn vertex(in: VertexInput) -> VertexOut {".into()
            });
            put!("    var o = default_vertex(in);".into());
            lines.extend(vert_body);
            put!("    return o;".into());
            put!("}".into());
            put!(String::new());
        }
        put!(if varyings {
            "fn surface(in: SurfaceInput, v: Varyings) -> Surface {".into()
        } else {
            "fn surface(in: SurfaceInput) -> Surface {".into()
        });
        put!("    var s = default_surface();".into());
        lines.extend(frag_body);
        if let Some((p, _)) = preview.take() {
            lines.extend(p);
        }
        if world_normals {
            put!("    s.normal_space = NORMAL_SPACE_WORLD;".into());
        }
        put!("    return s;".into());
        put!("}".into());
    }
    if synth_surface && let Some((p, _)) = preview.take() {
        put!("fn surface(in: SurfaceInput) -> Surface {".into());
        put!("    var s = default_surface();".into());
        lines.extend(p);
        put!("    return s;".into());
        put!("}".into());
    }
    let mut first_light = lines.last().is_none_or(|(l, _)| l.is_empty()) || own_sub.is_some();
    let mut add_fn = |lines: &mut Lines, f: Lines| {
        if f.is_empty() {
            return;
        }
        if !first_light {
            lines.push((String::new(), Vec::new()));
        }
        first_light = false;
        lines.extend(f);
    };
    add_fn(&mut lines, light_lines);
    add_fn(&mut lines, ambient_lines);
    if let Some(m) = forwards {
        let alias = m
            .module
            .rsplit("::")
            .next()
            .unwrap_or(&m.module)
            .to_string();
        add_fn(
            &mut lines,
            vec![
                (
                    "fn light(l: LightInput, s: Surface) -> vec3<f32> {".into(),
                    Vec::new(),
                ),
                (format!("    return {alias}::light(l, s);"), Vec::new()),
                ("}".into(), Vec::new()),
            ],
        );
        if m.has_ambient {
            add_fn(
                &mut lines,
                vec![
                    (
                        "fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {".into(),
                        Vec::new(),
                    ),
                    (format!("    return {alias}::ambient(a, s);"), Vec::new()),
                    ("}".into(), Vec::new()),
                ],
            );
        }
    }

    let mut wesl = String::with_capacity(lines.iter().map(|(l, _)| l.len() + 1).sum());
    let mut map = SourceMap::default();
    for (l, spans) in lines {
        wesl.push_str(&l);
        wesl.push('\n');
        map.lines.push(spans);
    }

    let mut requirements: BTreeSet<Requirement> = BTreeSet::new();
    let mut deprecated: Vec<(String, GraphDiagnostic)> = Vec::new();
    let mut all: Vec<&Prepared<'_>> = Vec::new();
    all.extend(main.as_ref());
    all.extend(light_unit.as_ref());
    all.extend(reg.units.iter().map(|u| &u.prep));
    all.extend(own_sub.as_ref().map(|u| &u.prep));
    for p in all {
        for &i in &p.live {
            if let Op::Call(path) = &p.ir.nodes[i].n.op
                && let Some(sig) = library.get(path)
            {
                requirements.extend(sig.requires.iter().cloned());
                if let Some(why) = &sig.meta.deprecated {
                    let n = p.ir.nodes[i].n;
                    deprecated.push((
                        path.clone(),
                        GraphDiagnostic::warning(
                            code::NODE,
                            format!("`{path}` is deprecated: {why}"),
                        )
                        .on_node(&n.id, n.src),
                    ));
                }
            }
        }
    }
    diags.extend(deprecated.into_iter().map(|(_, d)| d));
    diags.sort_by_key(|d| (d.line, d.col));
    Compiled {
        key: text_key(&wesl),
        wesl,
        source_map: map,
        layout,
        requirements: requirements.into_iter().collect(),
        diagnostics: diags,
    }
}
