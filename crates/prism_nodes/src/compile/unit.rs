//! One graph through passes 1 to 6 (resolve, structure, types, stages, canonical DAG): a
//! [`Prepared`] unit. A compile is one main unit, optionally the shared light graph's unit, and
//! one unit per distinct subgraph the live nodes call (each becomes a function of the module,
//! proposal §3.3).

use std::collections::HashSet;

use super::emit::{self, Dag};
use super::ir::{Ir, Lights};
use super::names::{self, Names};
use super::stage::{self, Chain, SubInfo, Subs};
use crate::diag::{GraphDiagnostic, code};
use crate::library::NodeLibrary;
use crate::model::*;
use crate::store::GraphStore;
use crate::ty::Ty;

/// What every unit of a compile reads from.
#[derive(Clone, Copy)]
pub(crate) struct Ctx<'a> {
    pub lib: &'a NodeLibrary,
    pub store: &'a GraphStore,
}

/// A graph after the front passes.
pub(crate) struct Prepared<'a> {
    pub ir: Ir<'a>,
    /// Every node an output reaches, producers first.
    pub live: Vec<usize>,
    pub dag: Dag,
    pub surface: Option<usize>,
    pub vertex: Option<usize>,
    pub light: Option<usize>,
    pub ambient: Option<usize>,
    /// `PostOutput` of a post graph.
    pub post: Option<usize>,
    /// `SpawnOutput` and `UpdateOutput` of a particle graph.
    pub spawn: Option<usize>,
    pub update: Option<usize>,
    /// The `SubOutput` nodes, in the order the subgraph declares its outputs.
    pub sub_outputs: Vec<usize>,
    /// The nodes a preview asked for that nothing reads and that do not compile on their own,
    /// with the reason (the rest of the graph is unaffected).
    pub bad: Vec<(usize, String)>,
}

/// A subgraph that becomes a function of the module.
pub(crate) struct SubUnit<'a> {
    pub path: String,
    pub prep: Prepared<'a>,
    /// The function's name.
    pub name: String,
    /// The `<Name>Out` struct when the subgraph has two outputs or more.
    pub out_struct: Option<String>,
    pub inputs: Vec<(String, Ty)>,
    pub outputs: Vec<(String, Ty)>,
    /// The `Subgraph` node of the compiled graph that first called it (the source map owner).
    pub caller: String,
}

/// Every subgraph the compile reaches, callees before callers (the order of the functions).
pub(crate) struct Registry<'a> {
    pub units: Vec<SubUnit<'a>>,
    pub subs: Subs,
    fn_names: Names,
    type_names: Names,
}

impl Registry<'_> {
    /// A free name for a function of the module.
    pub(crate) fn fn_name(&mut self, base: &str) -> String {
        self.fn_names.fresh(base)
    }

    /// A free name for a struct of the module.
    pub(crate) fn type_name(&mut self, base: &str) -> String {
        self.type_names.fresh(base)
    }

    pub(crate) fn new(module: &str) -> Self {
        let taken = [module.to_string(), "Varyings".to_string()];
        Self {
            units: Vec::new(),
            subs: Subs::new(),
            fn_names: Names::new(taken.clone()),
            type_names: Names::new(taken),
        }
    }
}

/// `wet_grade` as `WetGrade`.
pub(crate) fn pascal(s: &str) -> String {
    s.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn tag(diags: &mut [GraphDiagnostic], from: usize, file: Option<&str>) {
    if let Some(f) = file {
        for d in &mut diags[from..] {
            if d.file.is_empty() {
                d.file = f.to_string();
            }
        }
    }
}

/// Runs the front passes on `g`. `file` names the graph's file when it is not the one being
/// compiled (a subgraph or a light graph), so its diagnostics say where they are. `extras` are
/// nodes a preview wants to draw whether or not an output reads them (they are typed on their own,
/// and one that does not type is left out with its reason in [`Prepared::bad`] instead of failing
/// the compile). `None` means the graph had errors, and `diags` has them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare<'a>(
    g: &'a Graph,
    cx: Ctx<'a>,
    lights: &Lights,
    file: Option<&str>,
    extras: &[String],
    reg: &mut Registry<'a>,
    chain: &mut Vec<String>,
    diags: &mut Vec<GraphDiagnostic>,
) -> Option<Prepared<'a>> {
    let start = diags.len();
    let mut ir = Ir::new(g, cx.lib, cx.store);
    let ok = ir.structure(lights);
    let find = |ir: &Ir<'_>, f: fn(&Op) -> bool| ir.find_op(f);
    let surface = find(&ir, |o| matches!(o, Op::SurfaceOutput));
    let vertex = find(&ir, |o| matches!(o, Op::VertexOutput));
    let light = find(&ir, |o| matches!(o, Op::LightOutput));
    let ambient = find(&ir, |o| matches!(o, Op::AmbientOutput));
    let post = find(&ir, |o| matches!(o, Op::PostOutput));
    let spawn = find(&ir, |o| matches!(o, Op::SpawnOutput));
    let update = find(&ir, |o| matches!(o, Op::UpdateOutput));
    let mut sub_outputs = Vec::new();
    if let Kind::Subgraph { outputs, .. } = &g.kind {
        for o in outputs {
            if let Some(i) = ir.find_op(|op| matches!(op, Op::SubOutput(n) if *n == o.name)) {
                sub_outputs.push(i);
            }
        }
    }
    if !ok {
        diags.append(&mut ir.diags);
        tag(diags, start, file);
        return None;
    }
    // Light chains only exist where the graph writes them.
    let light = light.filter(|_| matches!(lights, Lights::Own));
    let ambient = ambient.filter(|_| matches!(lights, Lights::Own));

    // Types, for every node an output reads (a `Varying` carries its input into the other chain).
    let mut roots: Vec<usize> = Vec::new();
    roots.extend(surface);
    roots.extend(vertex);
    roots.extend(light);
    roots.extend(ambient);
    roots.extend(post);
    roots.extend(spawn);
    roots.extend(update);
    roots.extend(sub_outputs.iter().copied());
    let mut live = ir.post_order(&roots, true);
    ir.types(&live);
    if ir.diags.iter().any(GraphDiagnostic::is_error) {
        diags.append(&mut ir.diags);
        tag(diags, start, file);
        return None;
    }
    ir.check_defs(&live);
    if ir.diags.iter().any(GraphDiagnostic::is_error) {
        diags.append(&mut ir.diags);
        tag(diags, start, file);
        return None;
    }

    // The nodes a preview asked for that no output reads: each is typed alone, so one that does
    // not type costs only its own thumbnail. Their subgraphs are added the same way, below.
    let mut bad: Vec<(usize, String)> = Vec::new();
    if !extras.is_empty() {
        let live0: HashSet<usize> = live.iter().copied().collect();
        let mut typed = live0.clone();
        let mut good: Vec<usize> = Vec::new();
        for id in extras {
            let Some(&w) = ir.index.get(id.as_str()) else {
                continue;
            };
            if live0.contains(&w) || good.contains(&w) || bad.iter().any(|(i, _)| *i == w) {
                continue;
            }
            let order: Vec<usize> = ir
                .post_order(&[w], true)
                .into_iter()
                .filter(|i| !typed.contains(i))
                .collect();
            let before = ir.diags.len();
            ir.types(&order);
            typed.extend(order.iter().copied());
            let errs: Vec<GraphDiagnostic> = ir.diags.drain(before..).collect();
            let first = errs
                .iter()
                .find(|d| d.is_error())
                .map(|d| d.message.clone());
            // Warnings stay; the errors belong to the thumbnail.
            ir.diags.extend(errs.into_iter().filter(|d| !d.is_error()));
            if !ir.nodes[w].ok || first.is_some() {
                bad.push((
                    w,
                    first.unwrap_or_else(|| "it reads a node that has an error".into()),
                ));
            } else {
                good.push(w);
            }
        }
        if !good.is_empty() {
            let mut all_roots = roots.clone();
            all_roots.extend(good.iter().copied());
            live = ir.post_order(&all_roots, true);
        }
    }

    // The subgraphs the live nodes call, callees first.
    let mut failed = false;
    let real: HashSet<usize> = ir.post_order(&roots, true).into_iter().collect();
    for &i in &live {
        if let Op::Subgraph(path) = &ir.nodes[i].n.op {
            if real.contains(&i) {
                if !add_subgraph(
                    path,
                    &ir.nodes[i].n.id,
                    ir.nodes[i].n.src,
                    cx,
                    reg,
                    chain,
                    diags,
                ) {
                    failed = true;
                }
            } else {
                // A node only a preview reads: a subgraph that does not compile is its problem.
                let mut scratch = Vec::new();
                if !add_subgraph(
                    path,
                    &ir.nodes[i].n.id,
                    ir.nodes[i].n.src,
                    cx,
                    reg,
                    chain,
                    &mut scratch,
                ) {
                    let why = scratch.iter().find(|d| d.is_error()).map_or_else(
                        || "its subgraph does not compile".into(),
                        |d| d.message.clone(),
                    );
                    bad.push((i, why));
                }
            }
        }
    }
    if failed {
        diags.append(&mut ir.diags);
        tag(diags, start, file);
        return None;
    }

    // Stages: what each chain can read and where each node can sit.
    let mut stage = Vec::new();
    let frag = surface.map(|s| ir.post_order(&[s], false));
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
    let frag_nodes = frag.clone().unwrap_or_default();
    stage.extend(emit::check_stages(&ir, &frag_nodes, &vert));
    stage.extend(stage::check_chain(
        &ir,
        &frag_nodes,
        Chain::Fragment,
        &reg.subs,
    ));
    stage.extend(stage::check_chain(&ir, &vert, Chain::Vertex, &reg.subs));
    if let Some(l) = light {
        let nodes = ir.post_order(&[l], false);
        stage.extend(stage::check_chain(&ir, &nodes, Chain::Light, &reg.subs));
    }
    if let Some(a) = ambient {
        let nodes = ir.post_order(&[a], false);
        stage.extend(stage::check_chain(&ir, &nodes, Chain::Ambient, &reg.subs));
    }
    for (out, chain) in [
        (post, Chain::Post),
        (spawn, Chain::Spawn),
        (update, Chain::Update),
    ] {
        if let Some(o) = out {
            let nodes = ir.post_order(&[o], false);
            stage.extend(stage::check_chain(&ir, &nodes, chain, &reg.subs));
        }
    }
    if !sub_outputs.is_empty() {
        let nodes = ir.post_order(&sub_outputs, false);
        stage.extend(stage::check_chain(&ir, &nodes, Chain::Sub, &reg.subs));
    }
    if !stage.is_empty() {
        ir.diags.extend(stage);
        diags.append(&mut ir.diags);
        tag(diags, start, file);
        return None;
    }

    let dag = emit::canonicalize(&ir, &live);
    // Warnings (renames, deprecations) found on the way stay.
    diags.append(&mut ir.diags);
    tag(diags, start, file);
    Some(Prepared {
        ir,
        live,
        dag,
        surface,
        vertex,
        light,
        ambient,
        post,
        spawn,
        update,
        sub_outputs,
        bad,
    })
}

/// Compiles the subgraph `path` (once) into the registry. `false` when it has errors.
fn add_subgraph<'a>(
    path: &str,
    caller: &str,
    caller_src: Src,
    cx: Ctx<'a>,
    reg: &mut Registry<'a>,
    chain: &mut Vec<String>,
    diags: &mut Vec<GraphDiagnostic>,
) -> bool {
    if reg.subs.contains_key(path) {
        return true;
    }
    if let Some(at) = chain.iter().position(|p| p == path) {
        let mut cycle: Vec<&str> = chain[at..].iter().map(String::as_str).collect();
        cycle.push(path);
        diags.push(
            GraphDiagnostic::error(
                code::SUBGRAPH,
                format!("a subgraph cannot call itself: {}", cycle.join(" -> ")),
            )
            .on_node(caller, caller_src)
            .help("a subgraph is a function, and a function cannot be recursive: break the chain"),
        );
        return false;
    }
    let Some(sub) = cx.store.get(path) else {
        return true; // `Ir::new` reported it
    };
    let Kind::Subgraph { inputs, outputs } = &sub.kind else {
        return true;
    };
    let mut problems = header_problems(sub, inputs, outputs, path);
    if !problems.is_empty() {
        diags.append(&mut problems);
        return false;
    }
    chain.push(path.to_string());
    let prep = prepare(
        sub,
        cx,
        &Lights::Off("subgraph".into()),
        Some(path),
        &[],
        reg,
        chain,
        diags,
    );
    chain.pop();
    let Some(prep) = prep else {
        return false;
    };
    let (stage, why) = stage::sub_stage(&prep.ir, &prep.live, &reg.subs);
    let fname = reg.fn_names.fresh(&sub.name);
    if stage.is_empty() {
        diags.push(
            GraphDiagnostic::error(
                code::STAGE,
                format!(
                    "the subgraph `{}` has nodes that never share a chain{}",
                    sub.name,
                    why.as_deref().map(|w| format!(": {w}")).unwrap_or_default()
                ),
            )
            .help("split it in two subgraphs, one for each chain")
            .at(Src::default()),
        );
        let n = diags.len() - 1;
        diags[n].file = path.to_string();
        return false;
    }
    let out_struct = (outputs.len() > 1).then(|| {
        let base = format!("{}Out", pascal(&fname));
        reg.type_names.fresh(&base)
    });
    reg.subs.insert(
        path.to_string(),
        SubInfo {
            stage,
            why,
            name: fname.clone(),
        },
    );
    reg.units.push(SubUnit {
        path: path.to_string(),
        prep,
        name: fname,
        out_struct,
        inputs: inputs.iter().map(|p| (p.name.clone(), p.ty)).collect(),
        outputs: outputs.iter().map(|p| (p.name.clone(), p.ty)).collect(),
        caller: caller.to_string(),
    });
    true
}

/// What a subgraph's declared ports must satisfy.
fn header_problems(
    sub: &Graph,
    inputs: &[SubPort],
    outputs: &[SubPort],
    path: &str,
) -> Vec<GraphDiagnostic> {
    let mut out = Vec::new();
    let mut err = |msg: String, help: &str| {
        let mut d = GraphDiagnostic::error(code::SUBGRAPH, msg)
            .help(help)
            .at(Src::default());
        d.file = path.to_string();
        out.push(d);
    };
    if outputs.is_empty() {
        err(
            format!("the subgraph `{}` declares no output", sub.name),
            "add one to `kind: Subgraph(inputs: [..], outputs: [..])`",
        );
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for (what, ports) in [("input", inputs), ("output", outputs)] {
        for p in ports {
            if !names::is_ident(&p.name) || names::is_reserved(&p.name) {
                err(
                    format!(
                        "`{}` is not a name a subgraph {what} can have: it becomes a parameter of a WESL function",
                        p.name
                    ),
                    "use snake_case, not a WGSL keyword or a name the generated code uses (`in`, `s`, `o`, ..)",
                );
            }
            if what == "output" && p.ty.is_texture() {
                err(
                    format!(
                        "the output `{}` is a texture: a subgraph cannot return one",
                        p.name
                    ),
                    "textures go in as inputs only",
                );
            }
        }
        seen.clear();
        for p in ports {
            if !seen.insert(p.name.as_str()) {
                err(
                    format!("the subgraph declares the {what} `{}` twice", p.name),
                    "rename one of them",
                );
            }
        }
    }
    out
}
