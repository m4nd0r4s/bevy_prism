//! The compiler (proposal §3.1): `compile(graph, library, options)` is a pure function from a
//! [`Graph`] to the text of a `surface@1` user module, with a source map and diagnostics.
//!
//! The passes, in the order they run:
//!
//! 1. **Resolve**: library nodes by WESL path, property names against the layout.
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
//! Deterministic by construction: nothing iterates a `HashMap`, names come from labels and ops
//! (never ids), and position, comments and groups never enter the text.

mod cond;
mod emit;
mod ir;
mod names;

pub use cond::Cond;

use std::collections::BTreeSet;

use crate::contract::MAX_VARYINGS;
use crate::diag::{GraphDiagnostic, code};
use crate::library::{NodeLibrary, Requirement};
use crate::model::*;
use emit::{ChainKind, Gen, Root, Shared};
use ir::Ir;

/// What to compile for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Target {
    /// `bevy_prism::surface@1`.
    #[default]
    Surface1,
}

/// Why the text is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mode {
    /// The shader the loader hands to the pipeline (the header says to edit the graph).
    #[default]
    Live,
    /// "Convert to code": the same text with an `Exported from ..` header.
    Export,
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
    if !matches!(g.kind, Kind::Surface) {
        diags.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!("`kind: {}` is not compiled yet", g.kind.name()),
            )
            .help("only `kind: Surface` compiles today; post, particle, light and subgraph kinds arrive in later sessions"),
        );
    } else if g.contract != SURFACE_CONTRACT {
        diags.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!(
                    "`contract: \"{}\"` is not a target of this compiler",
                    g.contract
                ),
            )
            .help(format!("this Prism compiles `\"{SURFACE_CONTRACT}\"`")),
        );
    }
    match &g.settings.model {
        Model::Custom | Model::Graph(_) => diags.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!(
                    "`model: {}` needs `light()`, which this compiler does not write yet",
                    match &g.settings.model {
                        Model::Custom => "Custom",
                        _ => "Graph",
                    }
                ),
            )
            .help("hand-written and node-authored light models arrive with session G3; `Lit`, `Unlit`, `Toon`, `Foliage` and `Cloth` work now"),
        ),
        _ => {}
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

/// Compiles `graph` to the text of a `surface@1` user module (§3.1).
///
/// A `Call` that names a function by its earlier name (the sidecar's `renamed_from`) is compiled
/// as the new one, and a warning on the node says so: the graph is migrated in memory and the
/// next save writes the new path. A `Call` of a deprecated function (`@node(deprecated = ..)`)
/// gets a warning that says why.
pub fn compile(graph: &Graph, library: &NodeLibrary, options: &CompileOptions) -> Compiled {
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

fn compile_graph(graph: &Graph, library: &NodeLibrary, options: &CompileOptions) -> Compiled {
    let layout = graph.host.is_none().then(|| GraphLayout {
        name: graph.name.clone(),
        properties: graph.properties.clone(),
    });
    let mut diags = Vec::new();
    check_header(graph, &mut diags);
    if diags.iter().any(GraphDiagnostic::is_error) {
        return failed(diags, layout);
    }

    // 1-2. Resolve and structure.
    let mut ir = Ir::new(graph, library);
    let structured = ir.structure();
    if !structured {
        diags.append(&mut ir.diags);
        return failed(diags, layout);
    }
    let surface = ir
        .find_op(|o| matches!(o, Op::SurfaceOutput))
        .expect("structure() checked");
    let vertex = ir.find_op(|o| matches!(o, Op::VertexOutput));

    // 3. Types, for every node a chain reads (a `Varying` carries its input into the other chain).
    let mut roots = vec![surface];
    roots.extend(vertex);
    let live = ir.post_order(&roots, true);
    ir.types(&live);
    if ir.diags.iter().any(GraphDiagnostic::is_error) {
        diags.append(&mut ir.diags);
        return failed(diags, layout);
    }
    ir.check_defs(&live);
    if ir.diags.iter().any(GraphDiagnostic::is_error) {
        diags.append(&mut ir.diags);
        return failed(diags, layout);
    }

    // 4. Stages.
    let frag = ir.post_order(&[surface], false);
    let mut vroots: Vec<usize> = vertex.into_iter().collect();
    for &v in &live {
        if matches!(ir.nodes[v].n.op, Op::Varying)
            && let Some(Wire::From(s, _)) = ir.nodes[v].n.inputs.get("v").map(|p| &p.wire)
            && let Some(&j) = ir.index.get(s.as_str())
        {
            vroots.push(j);
        }
    }
    let vert = ir.post_order(&vroots, false);
    let stage = emit::check_stages(&ir, &frag, &vert);
    if !stage.is_empty() {
        ir.diags.extend(stage);
        diags.append(&mut ir.diags);
        return failed(diags, layout);
    }

    // 5-10. Canonical DAG, then the two chains.
    let dag = emit::canonicalize(&ir, &live);
    let module = graph.module_name().to_string();
    let mut shared = Shared::new();
    shared.scan(&ir, &live);

    let mut frag_roots = Vec::new();
    for (k, d) in ir.nodes[surface].decls.iter().enumerate() {
        if !matches!(dag.args[surface][k], ir::Arg::None) {
            frag_roots.push(Root {
                target: format!("s.{}", d.name),
                arg: dag.args[surface][k].clone(),
                node: surface,
                port: d.name.clone(),
            });
        }
    }
    let frag_body =
        Gen::new(&ir, &dag, &module, &mut shared, ChainKind::Fragment).body(&frag_roots);

    // The vertex function exists when there is a `VertexOutput` or a live `Varying`.
    let has_vertex = vertex.is_some() || !shared.varyings.is_empty();
    let mut vert_body = Vec::new();
    if has_vertex {
        let mut vroots_s = Vec::new();
        if let Some(vx) = vertex {
            for (k, d) in ir.nodes[vx].decls.iter().enumerate() {
                if !matches!(dag.args[vx][k], ir::Arg::None) {
                    vroots_s.push(Root {
                        target: format!("o.{}", d.name),
                        arg: dag.args[vx][k].clone(),
                        node: vx,
                        port: d.name.clone(),
                    });
                }
            }
        }
        for v in &shared.varyings {
            vroots_s.push(Root {
                target: format!("(*v).{}", v.name),
                arg: dag.args[v.node][0].clone(),
                node: v.node,
                port: "v".to_string(),
            });
        }
        let names: Vec<(usize, String)> = shared
            .varyings
            .iter()
            .map(|v| (v.node, v.name.clone()))
            .collect();
        let _ = names;
        vert_body = Gen::new(&ir, &dag, &module, &mut shared, ChainKind::Vertex).body(&vroots_s);
    }
    if shared.varyings.len() > MAX_VARYINGS {
        ir.diags.push(
            GraphDiagnostic::error(
                code::STAGE,
                format!(
                    "the graph has {} varyings; the maximum is {MAX_VARYINGS} (locations 10 to 15)",
                    shared.varyings.len()
                ),
            )
            .help("pack several values into one vector, or compute some of them per fragment"),
        );
        diags.append(&mut ir.diags);
        return failed(diags, layout);
    }

    // Assemble the text and the source map.
    let mut lines: Vec<(String, Vec<Span>)> = Vec::new();
    macro_rules! put {
        ($s:expr) => {
            lines.push(($s, Vec::new()))
        };
    }
    put!(match options.mode {
        Mode::Live => format!(
            "// Generated from {} (surface@1). Edit the graph, not this file.",
            options.path
        ),
        Mode::Export => format!(
            "// Exported from {}. This file is yours now; it no longer follows the graph.",
            options.path
        ),
    });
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
    let world_normals = graph.settings.normal_space == NormalSpace::World;
    if world_normals {
        contract.push("NORMAL_SPACE_WORLD");
    }
    put!(format!(
        "import bevy_prism::surface::{{{}}};",
        contract.join(", ")
    ));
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
    put!(format!("import prism_generated::{module};"));
    put!(String::new());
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
    if world_normals {
        put!("    s.normal_space = NORMAL_SPACE_WORLD;".into());
    }
    put!("    return s;".into());
    put!("}".into());

    let mut wesl = String::with_capacity(lines.iter().map(|(l, _)| l.len() + 1).sum());
    let mut map = SourceMap::default();
    for (l, spans) in lines {
        wesl.push_str(&l);
        wesl.push('\n');
        map.lines.push(spans);
    }

    let mut requirements: BTreeSet<Requirement> = BTreeSet::new();
    for &i in &live {
        if let Op::Call(p) = &ir.nodes[i].n.op
            && let Some(sig) = library.get(p)
        {
            requirements.extend(sig.requires.iter().cloned());
            if let Some(why) = &sig.meta.deprecated {
                let n = ir.nodes[i].n;
                ir.diags.push(
                    GraphDiagnostic::warning(code::NODE, format!("`{p}` is deprecated: {why}"))
                        .on_node(&n.id, n.src),
                );
            }
        }
    }
    diags.append(&mut ir.diags);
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
