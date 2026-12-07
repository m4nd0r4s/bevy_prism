//! The post and particle targets (proposal §3.4, session G8): `post(in: PostInput) -> vec4<f32>`
//! of a typed `PostProcessMaterial`, and `spawn(in: SpawnInput) -> L` and `update(in: UpdateInput,
//! p: L) -> L` of a typed `ParticleModule` with the layout `L`.
//!
//! They go through the same passes as a surface graph (resolve, structure, types, stages, the
//! canonical DAG) and the same [`Gen`]; what differs is the entry points and what the module
//! imports. The host owns the layout, so the graph declares what it reads (its properties, and for
//! a particle graph the layout's attributes in `kind: Particle(..)`) and the compiler emits
//! `<host>::params.<name>` as it does for a typed surface host.

use std::collections::BTreeSet;

use super::emit::{ChainKind, Gen, Root, RootShape, Shared};
use super::unit::{Ctx, Prepared, Registry, prepare};
use super::{CompileOptions, Compiled, Lines, Mode, Span, collect_requirements, sub_fn, text_key};
use crate::diag::{GraphDiagnostic, code};
use crate::library::NodeLibrary;
use crate::model::*;
use crate::store::GraphStore;

use super::ir::Lights;

/// `true` if a live node reads the host's generated module (`params`, a curve's function, ..).
fn reads_module(p: &Prepared<'_>) -> bool {
    p.live.iter().any(|&i| {
        matches!(
            p.ir.nodes[i].n.op,
            Op::Property(_) | Op::Curve(_) | Op::Gradient(_) | Op::PlayerParam(_)
        )
    })
}

/// `true` if a live node reads `life01` (the layout's helper, imported with its struct).
fn reads_life01(p: &Prepared<'_>) -> bool {
    p.live
        .iter()
        .any(|&i| matches!(&p.ir.nodes[i].n.op, Op::Input(f) if f == "life01"))
}

/// The roots of an output node: one per connected port, in the order of its ports.
fn roots_of(p: &Prepared<'_>, out: usize, target: impl Fn(&str) -> String) -> Vec<Root> {
    let mut roots = Vec::new();
    for (k, d) in p.ir.nodes[out].decls.iter().enumerate() {
        if !matches!(p.dag.args[out][k], super::ir::Arg::None) {
            roots.push(Root {
                target: target(&d.name),
                arg: p.dag.args[out][k].clone(),
                node: out,
                port: d.name.clone(),
                shape: RootShape::Keep,
            });
        }
    }
    roots
}

/// Compiles a `kind: Post` or `kind: Particle` graph.
pub(super) fn compile_target(
    graph: &Graph,
    library: &NodeLibrary,
    options: &CompileOptions,
    mut diags: Vec<GraphDiagnostic>,
    failed: fn(Vec<GraphDiagnostic>, Option<super::GraphLayout>) -> Compiled,
) -> Compiled {
    let store: &GraphStore = &options.store;
    let cx = Ctx {
        lib: library,
        store,
    };
    if matches!(options.mode, Mode::Preview(_) | Mode::PreviewNode(_)) {
        diags.push(
            GraphDiagnostic::error(
                code::STRUCTURE,
                format!(
                    "a `kind: {}` graph has no thumbnails: its nodes work on a post pixel or a particle, not on a surface",
                    graph.kind.name()
                ),
            )
            .help("the Nodes tab shows `no thumbnails` for it"),
        );
        return failed(diags, None);
    }
    if graph.host.is_none() {
        diags.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!(
                    "a `kind: {}` graph needs a host: the Rust type that owns the layout",
                    graph.kind.name()
                ),
            )
            .help(match graph.kind {
                Kind::Post => "write `host: \"vignette\"`, the `name` of the `PostProcessMaterial` type (there is no dynamic post effect)",
                _ => "write `host: \"embers\"`, the `NAME` of the `ParticleModule` type (there is no dynamic particle module)",
            }),
        );
        return failed(diags, None);
    }
    let module = graph.module_name().to_string();
    let mut reg = Registry::new(&module);
    let mut chain: Vec<String> = vec![options.path.clone()];
    let Some(main) = prepare(
        graph,
        cx,
        &Lights::Off(graph.kind.name().to_string()),
        None,
        &[],
        &mut reg,
        &mut chain,
        &mut diags,
    ) else {
        return failed(diags, None);
    };

    let mut shared = Shared::new();
    for u in &reg.units {
        shared.define_function(&u.path, &u.name);
    }
    shared.scan(&main.ir, &main.live);
    for u in &reg.units {
        shared.scan(&u.prep.ir, &u.prep.live);
    }

    // What is imported from the host's contract, and the functions.
    let mut fns: Lines = Vec::new();
    let mut contract_imports: Vec<String> = Vec::new();
    match &graph.kind {
        Kind::Post => {
            contract_imports.push("import bevy_prism::post::PostInput;".into());
            let out = main.post.expect("structure checked the output");
            fns.push(("fn post(in: PostInput) -> vec4<f32> {".into(), Vec::new()));
            let roots = roots_of(&main, out, |_| "return".into());
            if roots.is_empty() {
                fns.push(("    return in.color;".into(), Vec::new()));
            } else {
                fns.extend(
                    Gen::new(&main.ir, &main.dag, &module, &mut shared, ChainKind::Post)
                        .reserve(["in".to_string()])
                        .body(&roots),
                );
            }
            fns.push(("}".into(), Vec::new()));
        }
        Kind::Particle { .. } => {
            let (layout_module, layout) = graph.kind.particle_layout().expect("a particle graph");
            let mut names = vec![layout.clone(), "SpawnInput".into(), "UpdateInput".into()];
            if reads_life01(&main) {
                names.push("life01".into());
            }
            contract_imports.push(format!("import {layout_module}::{{{}}};", names.join(", ")));
            let reserved = vec!["in".to_string(), "p".to_string(), "q".to_string()];
            let (spawn, update) = (
                main.spawn.expect("structure checked the output"),
                main.update.expect("structure checked the output"),
            );
            fns.push((
                format!("fn spawn(in: SpawnInput) -> {layout} {{"),
                Vec::new(),
            ));
            fns.push(("    var p = in.particle;".into(), Vec::new()));
            let roots = roots_of(&main, spawn, |a| format!("p.{a}"));
            fns.extend(
                Gen::new(&main.ir, &main.dag, &module, &mut shared, ChainKind::Spawn)
                    .reserve(reserved.clone())
                    .body(&roots),
            );
            fns.push(("    return p;".into(), Vec::new()));
            fns.push(("}".into(), Vec::new()));
            fns.push((String::new(), Vec::new()));
            fns.push((
                format!("fn update(in: UpdateInput, p: {layout}) -> {layout} {{"),
                Vec::new(),
            ));
            fns.push(("    var q = p;".into(), Vec::new()));
            let roots = roots_of(&main, update, |a| format!("q.{a}"));
            fns.extend(
                Gen::new(&main.ir, &main.dag, &module, &mut shared, ChainKind::Update)
                    .reserve(reserved)
                    .body(&roots),
            );
            fns.push(("    return q;".into(), Vec::new()));
            fns.push(("}".into(), Vec::new()));
        }
        _ => unreachable!("compile_target is for post and particle graphs"),
    }
    let sub_lines: Vec<Lines> = reg
        .units
        .iter()
        .map(|u| sub_fn(u, &mut shared, &module))
        .collect();

    let mut lines: Lines = Vec::new();
    macro_rules! put {
        ($s:expr) => {
            lines.push(($s, Vec::new()))
        };
    }
    let contract_name = graph.kind.default_contract();
    put!(match &options.mode {
        Mode::Export => format!(
            "// Exported from {}. This file is yours now; it no longer follows the graph.",
            options.path
        ),
        _ => format!(
            "// Generated from {} ({contract_name}). Edit the graph, not this file.",
            options.path
        ),
    });
    for i in contract_imports {
        put!(i);
    }
    for (m, fs) in &shared.calls {
        let list: Vec<String> = fs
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
    if reads_module(&main) || reg.units.iter().any(|u| reads_module(&u.prep)) {
        put!(format!("import prism_generated::{module};"));
    }
    put!(String::new());
    for l in sub_lines {
        lines.extend(l);
        put!(String::new());
    }
    lines.extend(fns);

    let mut wesl = String::with_capacity(lines.iter().map(|(l, _)| l.len() + 1).sum());
    let mut map = super::SourceMap::default();
    for (l, spans) in lines {
        wesl.push_str(&l);
        wesl.push('\n');
        map.lines.push(spans);
    }

    let mut all: Vec<&Prepared<'_>> = vec![&main];
    all.extend(reg.units.iter().map(|u| &u.prep));
    let (requirements, deprecated) = collect_requirements(&all, library);
    diags.extend(deprecated);
    diags.sort_by_key(|d| (d.line, d.col));
    let _: Option<&Span> = None;
    let _: BTreeSet<u8> = BTreeSet::new();
    Compiled {
        key: text_key(&wesl),
        wesl,
        source_map: map,
        layout: None,
        requirements,
        diagnostics: diags,
        previews: Vec::new(),
        animated: BTreeSet::new(),
    }
}
