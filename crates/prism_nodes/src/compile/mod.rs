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
mod preview;
mod stage;
mod target;
mod unit;

pub use cond::Cond;
pub use fix::{
    FixError, can_mute, enum_flag, node_types, route_through_custom, shader_def_name, type_check,
};
pub use preview::{
    ATLAS_TILES, NodePreview, PREVIEW_LIGHT_DIR, PREVIEW_LIGHT_PARAM, PreviewChain, PreviewKind,
    PreviewState, TILE_PX,
};

use std::collections::BTreeSet;

use crate::contract::MAX_VARYINGS;
use crate::diag::{GraphDiagnostic, code, did_you_mean};
use crate::library::{NodeLibrary, Requirement};
use crate::model::*;
use crate::store::{GraphStore, LightModule};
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
    /// **The thumbnails** (proposal §4.2, session G7): the module's `surface()` is an `Unlit`
    /// material that draws, in tile `k` of an atlas, the value of node `k` of this list (the tile
    /// carries `MeshTag(k)`): **one `switch` over `in.tag`**, one pipeline for the whole graph.
    /// The nodes need not be read by an output (a node nothing reads is previewed as a surface
    /// value). A node that cannot be drawn is reported in [`Compiled::previews`] with its reason
    /// and left out of the switch; the rest still compile. A light or ambient node is evaluated
    /// with **one fixed directional light** and the sphere's normal (`l` and `a`; `s` is the
    /// graph's own surface when the chain reads it); every `Input("world_position")` is made
    /// relative to the tile, and `uv` is the tile's. A value is drawn as gray (`f32`), `rg`
    /// (`vec2`), `rgb` (`vec3`) or `rgb` over a checkerboard (`vec4`), clamped and hatched in
    /// orange where it was outside `[0, 1]`; integers get a color for each value.
    Preview(Vec<String>),
    /// **"Preview this node"**: the material's own `surface()` with one node's value in
    /// `emissive` (for an `Unlit` material), drawn on the material's sphere with its real
    /// textures and values. The node is named by its id; a light or ambient node gets the
    /// synthesised light of [`Mode::Preview`] (`l` is `normalize(0.5, 0.8, 0.4)`, radiance 1,
    /// shadow 1) with the sphere's normal, `a` the same normal with no occlusion, `s` the graph's
    /// own surface. The graph's `light()` and `ambient()` are not written.
    PreviewNode(String),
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
    /// A preview ([`Mode::Preview`], [`Mode::PreviewNode`]) reads the direction of its light from
    /// the material's param [`PREVIEW_LIGHT_PARAM`] (`<module>::params.pv_light`, which the
    /// editor's preview material declares) instead of the constant
    /// [`PREVIEW_LIGHT_DIR`]: the light can then be rotated with a uniform write, no compile.
    pub preview_light: bool,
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
    /// A preview compile ([`Mode::Preview`], [`Mode::PreviewNode`]): what each requested node
    /// shows, or why it has no thumbnail. Empty otherwise.
    pub previews: Vec<NodePreview>,
    /// The nodes whose value changes in time: `Time` and `SinTime` and everything downstream of
    /// them in this graph (§4.10, M3). The canvas draws a flow along the wires they feed. A
    /// subgraph node counts only through its inputs: what a subgraph does with `Time` inside is
    /// not looked into.
    pub animated: BTreeSet<String>,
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
        previews: Vec::new(),
        animated: BTreeSet::new(),
    }
}

/// The nodes of `graph` whose value changes in time: a `Time` or `SinTime` node and every node
/// that reads one of those nodes, directly or through other nodes (the wires the canvas animates).
pub fn animated_nodes(graph: &Graph) -> BTreeSet<String> {
    let mut animated: BTreeSet<String> = graph
        .nodes
        .iter()
        .filter(|n| matches!(n.op, Op::Time | Op::SinTime))
        .map(|n| n.id.clone())
        .collect();
    // Nodes are not stored in dependency order: walk until nothing is added.
    loop {
        let before = animated.len();
        for n in &graph.nodes {
            if animated.contains(&n.id) {
                continue;
            }
            let reads = n.inputs.0.iter().any(|p| match &p.wire {
                Wire::From(src, _) => animated.contains(src),
                Wire::Const(_) => false,
            });
            if reads {
                animated.insert(n.id.clone());
            }
        }
        if animated.len() == before {
            return animated;
        }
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
    if g.contract != g.kind.default_contract() {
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

/// The first node, upstream of `SurfaceOutput.normal`, that makes a **world-space** vector, when
/// the material reads that port as tangent space (`settings.normal_space: Tangent`, the default).
/// The value stays a world normal through the nodes that only pass it on (`Reroute`,
/// `StaticSwitch`, `Normalize`, `Mix`, `Select`); anything else (a texture sample, arithmetic)
/// may well have turned it into something else, and is not followed.
fn world_normal_source<'a>(
    g: &'a Graph,
    lib: &NodeLibrary,
    start: &'a str,
) -> Option<(&'a Node, String)> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut todo = vec![start];
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(n) = g.node(id) else { continue };
        let follow = |ports: &[&str], todo: &mut Vec<&'a str>| {
            for p in ports {
                if let Some(Wire::From(src, _)) = n.inputs.get(p).map(|p| &p.wire) {
                    todo.push(src.as_str());
                }
            }
        };
        match &n.op {
            Op::Input(f) if f == "world_normal" => {
                return Some((n, "`Input(world_normal)` is a world-space normal".into()));
            }
            Op::Transform(_, Space::World, XKind::Normal | XKind::Direction) => {
                return Some((n, "this `Transform` makes a world-space vector".into()));
            }
            Op::Call(path) => {
                if lib
                    .get(path)
                    .is_some_and(|s| s.out_space == Some(Space::World))
                {
                    let title = lib
                        .get(path)
                        .map_or("a library node", |s| s.meta.title.as_str());
                    return Some((n, format!("`{title}` returns a world-space normal")));
                }
            }
            Op::Reroute => follow(&["v"], &mut todo),
            Op::StaticSwitch(_) => follow(&["on", "off"], &mut todo),
            Op::Normalize => follow(&["v"], &mut todo),
            Op::Mix => follow(&["a", "b"], &mut todo),
            Op::Select => follow(&["f", "t"], &mut todo),
            _ => {}
        }
    }
    None
}

/// The diagnostic of prism-c9z.43: a world-space normal wired into `SurfaceOutput.normal` while
/// the material reads the port as tangent space draws a wrong picture and says nothing. The help
/// names the fix; the editor offers it as one click (`NodesPanelCommand::SetSettings`).
pub const NORMAL_SPACE_HELP: &str = "set `normal_space: World` in `settings`";

fn check_normal_space(g: &Graph, lib: &NodeLibrary, diags: &mut Vec<GraphDiagnostic>) {
    if !matches!(g.kind, Kind::Surface) || g.settings.normal_space != NormalSpace::Tangent {
        return;
    }
    for out in g.nodes.iter().filter(|n| matches!(n.op, Op::SurfaceOutput)) {
        let Some(port) = out.inputs.get("normal") else {
            continue;
        };
        let Wire::From(src, _) = &port.wire else {
            continue;
        };
        if let Some((node, why)) = world_normal_source(g, lib, src) {
            diags.push(
                GraphDiagnostic::warning(
                    code::CONTRACT,
                    format!(
                        "`SurfaceOutput.normal` is read as a tangent-space normal, but {why} (node `{}`)",
                        node.id
                    ),
                )
                .on_port(&out.id, "normal", out.src, Some(port.src))
                .help(NORMAL_SPACE_HELP),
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
    let mut c = compile_named(graph, library, options);
    c.animated = animated_nodes(graph);
    c
}

fn compile_named(graph: &Graph, library: &NodeLibrary, options: &CompileOptions) -> Compiled {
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
    // Muted nodes are bypassed (M1): the compiler never sees them, in this graph or in a subgraph.
    let bypassed;
    let graph = match fix::bypass_muted(graph, library, &options.store) {
        Some(g) => {
            bypassed = g;
            &bypassed
        }
        None => graph,
    };
    let bypassed_store = fix::bypass_store(&options.store, library);
    let options_b;
    let options = match bypassed_store {
        Some(store) => {
            options_b = CompileOptions {
                store,
                ..options.clone()
            };
            &options_b
        }
        None => options,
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
    check_normal_space(graph, library, &mut diags);
    if diags.iter().any(GraphDiagnostic::is_error) {
        return failed(diags, layout);
    }
    // The post and particle targets (G8) have their own entry points and imports.
    if matches!(graph.kind, Kind::Post | Kind::Particle { .. }) {
        return target::compile_target(graph, library, options, diags, failed);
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
    // A subgraph compiled on its own has no module (it is pure and imports nothing of one): its
    // function keeps its own name instead of taking `_2` against the module that is not there.
    let mut reg = Registry::new(if matches!(graph.kind, Kind::Subgraph { .. }) {
        ""
    } else {
        &module
    });
    let mut chain: Vec<String> = vec![options.path.clone()];

    // 1-6 for every unit. A preview asks for its nodes to be typed whether or not an output
    // reads them.
    let preview_ids: Vec<String> = match &options.mode {
        Mode::Preview(ids) => ids.clone(),
        Mode::PreviewNode(id) => vec![id.clone()],
        _ => Vec::new(),
    };
    let Some(main) = prepare(
        graph,
        cx,
        &lights_of(graph),
        None,
        &preview_ids,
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
                &[],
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

    // A preview decides which chains are written, so it is planned first: the thumbnails write
    // none of them (each `case` evaluates its own node), a node of the surface chain is
    // evaluated on its own, and a light or ambient node reads the graph's own surface chain.
    let light_dir = if options.preview_light {
        format!("{module}::params.{}", preview::PREVIEW_LIGHT_PARAM)
    } else {
        PREVIEW_LIGHT_DIR.to_string()
    };
    let mut previews: Vec<NodePreview> = Vec::new();
    let mut atlas: Option<(Lines, bool, bool)> = None;
    let mut one: Option<(&Prepared<'_>, preview::Plan)> = None;
    match &options.mode {
        Mode::Preview(ids) => match &main {
            Some(m) => {
                let (plans, report) = preview::plans_for(m, library, ids, &m.bad);
                let uses = |k: ChainKind| plans.iter().flatten().any(|p| p.chain == k);
                let (light, ambient) = (uses(ChainKind::Light), uses(ChainKind::Ambient));
                atlas = Some((
                    preview::atlas_lines(m, &plans, &mut shared, &module, &light_dir),
                    light,
                    ambient,
                ));
                previews = report;
            }
            None => {
                diags.push(GraphDiagnostic::error(
                    code::STRUCTURE,
                    "a subgraph has nothing to preview on its own",
                ));
                return failed(diags, layout);
            }
        },
        Mode::PreviewNode(id) => {
            let unit = [light_unit.as_ref(), main.as_ref()]
                .into_iter()
                .flatten()
                .find(|u| u.ir.index.contains_key(id.as_str()));
            let found = match unit {
                Some(u) => {
                    preview::plan(u, library, u.ir.index[id.as_str()], &u.bad).map(|pl| (u, pl))
                }
                None => Err(format!("there is no node `{id}`")),
            };
            match found {
                Ok((u, pl)) => {
                    previews.push(NodePreview {
                        node: id.clone(),
                        tag: 0,
                        state: PreviewState::Ready {
                            kind: pl.kind,
                            chain: match pl.chain {
                                ChainKind::Light => PreviewChain::Light,
                                ChainKind::Ambient => PreviewChain::Ambient,
                                _ => PreviewChain::Surface,
                            },
                        },
                    });
                    one = Some((u, pl));
                }
                Err(why) => {
                    diags.push(
                        GraphDiagnostic::error(
                            code::STRUCTURE,
                            format!("the node `{id}` has no preview: {why}"),
                        )
                        .help("a preview shows a node that has a value: not an output node, a `Varying`, a vertex-chain node or a texture-sampling-with-derivatives one"),
                    );
                    return failed(diags, layout);
                }
            }
        }
        _ => {}
    }
    let surface_chain = atlas.is_none()
        && one
            .as_ref()
            .is_none_or(|(_, p)| matches!(p.chain, ChainKind::Light | ChainKind::Ambient));

    // The chains.
    let mut frag_body = Vec::new();
    let mut frag_names: Vec<String> = Vec::new();
    let mut vert_body = Vec::new();
    let mut has_vertex = false;
    if surface_chain
        && let Some(m) = &main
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
    let previewing = matches!(options.mode, Mode::Preview(_) | Mode::PreviewNode(_));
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
    // What the preview adds to `surface()`, and which light types it imports.
    let mut preview: Option<(Lines, bool, bool)> = atlas;
    if let Some((u, pl)) = &one {
        let lines =
            preview::node_lines(u, pl, &mut shared, &module, frag_names.clone(), &light_dir);
        preview = Some((
            lines,
            pl.chain == ChainKind::Light,
            pl.chain == ChainKind::Ambient,
        ));
    }
    let atlas_mode = matches!(options.mode, Mode::Preview(_));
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
        Mode::Preview(ids) => format!(
            "// Preview of {} nodes of {}: the editor's thumbnails, not the material.",
            ids.len(),
            options.path
        ),
        Mode::PreviewNode(id) => format!(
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
    let (preview_light, preview_ambient) = preview.as_ref().map_or((false, false), |p| (p.1, p.2));
    let mut types: Vec<&str> = Vec::new();
    if has_light || preview_light {
        types.push("LightInput");
    }
    if has_ambient || preview_ambient {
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
        if atlas_mode {
            lines.extend(preview::atlas_helpers());
            put!(String::new());
        }
        put!(if varyings {
            "fn surface(in: SurfaceInput, v: Varyings) -> Surface {".into()
        } else {
            "fn surface(in: SurfaceInput) -> Surface {".into()
        });
        put!("    var s = default_surface();".into());
        lines.extend(frag_body);
        if let Some((p, ..)) = preview.take() {
            lines.extend(p);
        }
        if world_normals {
            put!("    s.normal_space = NORMAL_SPACE_WORLD;".into());
        }
        put!("    return s;".into());
        put!("}".into());
    }
    if synth_surface && let Some((p, ..)) = preview.take() {
        if atlas_mode {
            lines.extend(preview::atlas_helpers());
            put!(String::new());
        }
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

    let mut all: Vec<&Prepared<'_>> = Vec::new();
    all.extend(main.as_ref());
    all.extend(light_unit.as_ref());
    all.extend(reg.units.iter().map(|u| &u.prep));
    all.extend(own_sub.as_ref().map(|u| &u.prep));
    let (requirements, deprecated) = collect_requirements(&all, library);
    diags.extend(deprecated);
    diags.sort_by_key(|d| (d.line, d.col));
    Compiled {
        key: text_key(&wesl),
        wesl,
        source_map: map,
        layout,
        requirements,
        diagnostics: diags,
        previews,
        animated: BTreeSet::new(),
    }
}

/// What the live `Call` nodes of `units` require of the contract (`@requires`), and a warning for
/// each deprecated function they call.
fn collect_requirements(
    units: &[&Prepared<'_>],
    library: &NodeLibrary,
) -> (Vec<Requirement>, Vec<GraphDiagnostic>) {
    let mut requirements: BTreeSet<Requirement> = BTreeSet::new();
    let mut deprecated: Vec<GraphDiagnostic> = Vec::new();
    for p in units {
        for &i in &p.live {
            if let Op::Call(path) = &p.ir.nodes[i].n.op
                && let Some(sig) = library.get(path)
            {
                requirements.extend(sig.requires.iter().cloned());
                if let Some(why) = &sig.meta.deprecated {
                    let n = p.ir.nodes[i].n;
                    deprecated.push(
                        GraphDiagnostic::warning(
                            code::NODE,
                            format!("`{path}` is deprecated: {why}"),
                        )
                        .on_node(&n.id, n.src),
                    );
                }
            }
        }
    }
    (requirements.into_iter().collect(), deprecated)
}
