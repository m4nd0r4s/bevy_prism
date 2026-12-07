//! Passes 1 to 3 of the compiler (proposal §3.1): resolve, structure and types.
//!
//! The graph becomes an [`Ir`]: one [`INode`] per node with its input ports resolved to wires of
//! known type (an [`Arg`], with the implicit conversion that makes it fit) and its output ports.
//! Every `graph::type` diagnostic comes from here: naga's validation errors only name the function
//! (finding of spike G0, prism-c9z.25), so the type checker is mandatory.

use std::collections::{HashMap, HashSet};

use super::cond::Cond;
use crate::contract::{self, SURFACE_INPUT, VERTEX_INPUT};
use crate::diag::{GraphDiagnostic, code, did_you_mean, suggestion};
use crate::library::{NodeLibrary, StageReq};
use crate::lit::Lit;
use crate::model::*;
use crate::ops::{self, OutRule, PK, PortDecl};
use crate::store::GraphStore;
use crate::ty::{Conv, Scalar, Ty, convert};

/// What feeds an input port, after the type pass.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Arg {
    /// Output `out` of node `src`, converted by `conv`.
    Wire { src: usize, out: usize, conv: Conv },
    /// A constant (a `Const` wire or the port's default), converted by `conv`.
    Lit { lit: Lit, conv: Conv },
    /// Unconnected, and fine.
    None,
}

/// An output port of a node.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutDecl {
    pub name: String,
    pub ty: Ty,
    /// `.member` read from the node's value (`rgb`, `x`, `f1`'s `x`).
    pub member: Option<String>,
}

/// A node with its ports resolved.
pub(crate) struct INode<'a> {
    pub n: &'a Node,
    pub decls: Vec<PortDecl>,
    pub args: Vec<Arg>,
    pub outs: Vec<OutDecl>,
    /// The output `From("node")` means; `None` when the node has several and wants a name.
    pub default_out: Option<usize>,
    /// The polymorphic `T`'s width (1 when it does not apply).
    pub width: u8,
    pub cond: Option<Cond>,
    /// Typed without errors.
    pub ok: bool,
}

/// How the graph being compiled treats the light chains (the output nodes `LightOutput` and
/// `AmbientOutput`), by its kind and `settings.model`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lights {
    /// `model: Graph` or `kind: Light`: the graph writes `light()` and may write `ambient()`.
    Own,
    /// `model: Graph("path")`: the chains are the shared light graph's, this graph has none.
    Shared(String),
    /// Any other model: the chains are not written (a `LightOutput` here is a mistake).
    Off(String),
}

/// Where the first node of an op sits (id and position).
type At = Option<(String, Src)>;
/// Finds the first node whose op matches.
pub(crate) trait FirstOf<'a>: Fn(&Ir<'a>, fn(&Op) -> bool) -> At {}
impl<'a, F: Fn(&Ir<'a>, fn(&Op) -> bool) -> At> FirstOf<'a> for F {}
/// Reports a `graph::structure` error (message, help, node).
pub(crate) trait ReportStructure<'a>:
    FnMut(&mut Ir<'a>, String, Option<String>, At)
{
}
impl<'a, F: FnMut(&mut Ir<'a>, String, Option<String>, At)> ReportStructure<'a> for F {}

pub(crate) struct Ir<'a> {
    pub g: &'a Graph,
    pub lib: &'a NodeLibrary,
    pub store: &'a GraphStore,
    pub nodes: Vec<INode<'a>>,
    pub index: HashMap<&'a str, usize>,
    pub diags: Vec<GraphDiagnostic>,
}

/// `Texture2d` for a texture, WGSL otherwise (what the messages call a type).
pub(crate) fn show(ty: Ty) -> String {
    if ty.is_texture() {
        ty.name()
    } else {
        ty.wgsl()
    }
}

fn ids<'a>(it: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut v: Vec<&str> = it.into_iter().collect();
    v.sort_unstable();
    v
}

/// The resolved source of a port.
enum Source {
    Node { src: usize, out: usize, ty: Ty },
    Lit(Lit),
}

impl Source {
    fn ty(&self) -> Ty {
        match self {
            Source::Node { ty, .. } => *ty,
            Source::Lit(l) => l.ty(),
        }
    }
}

impl<'a> Ir<'a> {
    pub(crate) fn new(g: &'a Graph, lib: &'a NodeLibrary, store: &'a GraphStore) -> Self {
        let mut ir = Ir {
            g,
            lib,
            store,
            nodes: Vec::with_capacity(g.nodes.len()),
            index: HashMap::with_capacity(g.nodes.len()),
            diags: Vec::new(),
        };
        for n in &g.nodes {
            let i = ir.nodes.len();
            let (decls, ok) = match ops::ports(&n.op, lib, store, Some(&g.kind)) {
                Some(d) => (d, true),
                None => {
                    ir.diags.push(match &n.op {
                        Op::Subgraph(path) => unknown_subgraph(n, path, store),
                        _ => unknown_call(n, lib),
                    });
                    (Vec::new(), false)
                }
            };
            ir.nodes.push(INode {
                n,
                args: vec![Arg::None; decls.len()],
                decls,
                outs: Vec::new(),
                default_out: None,
                width: 1,
                cond: None,
                ok,
            });
            if ir.index.insert(n.id.as_str(), i).is_some() {
                ir.diags.push(
                    GraphDiagnostic::error(
                        code::STRUCTURE,
                        format!("the node id `{}` is used twice", n.id),
                    )
                    .on_node(&n.id, n.src)
                    .help("ids must be unique: rename one of them"),
                );
                ir.nodes[i].ok = false;
                // The first one keeps the id.
                let first = ir.index[n.id.as_str()];
                ir.index.insert(n.id.as_str(), first.min(i));
            }
        }
        ir
    }

    fn port_diag(&self, i: usize, port: &str, code: &'static str, msg: String) -> GraphDiagnostic {
        let n = self.nodes[i].n;
        GraphDiagnostic::error(code, msg).on_port(
            &n.id,
            port,
            n.src,
            n.inputs.get(port).map(|p| p.src),
        )
    }

    fn node_diag(&self, i: usize, code: &'static str, msg: String) -> GraphDiagnostic {
        let n = self.nodes[i].n;
        GraphDiagnostic::error(code, msg).on_node(&n.id, n.src)
    }

    // ----- Structure (pass 2) -----

    /// Missing nodes and ports, wire cycles, the output nodes. Returns `false` when the graph
    /// cannot be typed.
    pub(crate) fn structure(&mut self, lights: &Lights) -> bool {
        let before = self.diags.iter().filter(|d| d.is_error()).count();
        // Input ports that exist, wires from nodes that exist.
        for i in 0..self.nodes.len() {
            let n = self.nodes[i].n;
            if !self.nodes[i].ok {
                continue;
            }
            let names: Vec<String> = self.nodes[i].decls.iter().map(|d| d.name.clone()).collect();
            for p in &n.inputs.0 {
                if !names.contains(&p.name) {
                    let help = if names.is_empty() {
                        format!("`{}` has no input ports", n.op.name())
                    } else {
                        suggestion(&p.name, names.iter().map(String::as_str), "inputs")
                    };
                    self.diags.push(
                        self.port_diag(
                            i,
                            &p.name,
                            code::INPUT,
                            format!("`{}` has no input `{}`", op_title(&n.op), p.name),
                        )
                        .help(help),
                    );
                }
                if let Wire::From(src, _) = &p.wire
                    && !self.index.contains_key(src.as_str())
                {
                    let mut d = self.port_diag(
                        i,
                        &p.name,
                        code::INPUT,
                        format!(
                            "`{}`.{} is wired from `{src}`, which does not exist",
                            n.id, p.name
                        ),
                    );
                    if let Some(s) = did_you_mean(src, self.index.keys().copied()) {
                        d = d.help(format!("did you mean `{s}`?"));
                    }
                    self.diags.push(d);
                }
            }
        }
        self.foreign_ops();
        self.outputs_check(lights);
        self.cycles();
        self.diags.iter().filter(|d| d.is_error()).count() == before
    }

    /// The output nodes the graph's kind asks for, and the ones it must not have.
    fn outputs_check(&mut self, lights: &Lights) {
        let count = |ir: &Self, f: fn(&Op) -> bool| ir.g.nodes.iter().filter(|n| f(&n.op)).count();
        let surface = count(self, |o| matches!(o, Op::SurfaceOutput));
        let vertex = count(self, |o| matches!(o, Op::VertexOutput));
        let light = count(self, |o| matches!(o, Op::LightOutput));
        let ambient = count(self, |o| matches!(o, Op::AmbientOutput));
        let sub = count(self, |o| matches!(o, Op::SubOutput(_)));
        let first = |ir: &Self, f: fn(&Op) -> bool| {
            ir.g.nodes
                .iter()
                .find(|n| f(&n.op))
                .map(|n| (n.id.clone(), n.src))
        };
        let mut err =
            |ir: &mut Self, msg: String, help: Option<String>, at: Option<(String, Src)>| {
                let mut d = GraphDiagnostic::error(code::STRUCTURE, msg);
                d = match at {
                    Some((id, src)) => d.on_node(&id, src),
                    None => d.at(Src::default()),
                };
                if let Some(h) = help {
                    d = d.help(h);
                }
                ir.diags.push(d);
            };
        match &self.g.kind {
            Kind::Surface => {
                if surface != 1 {
                    err(
                        self,
                        format!(
                            "a surface graph needs exactly one `SurfaceOutput`, found {surface}"
                        ),
                        Some(
                            "add a `SurfaceOutput` node and connect `base_color`, `roughness`, .."
                                .into(),
                        ),
                        None,
                    );
                }
                if vertex > 1 {
                    err(
                        self,
                        "a surface graph has at most one `VertexOutput`".into(),
                        None,
                        None,
                    );
                }
                self.light_outputs(lights, light, ambient, &first, &mut err);
            }
            Kind::Light => {
                for (n, what, f) in [
                    (
                        surface,
                        "SurfaceOutput",
                        (|o: &Op| matches!(o, Op::SurfaceOutput)) as fn(&Op) -> bool,
                    ),
                    (vertex, "VertexOutput", |o: &Op| {
                        matches!(o, Op::VertexOutput)
                    }),
                ] {
                    if n > 0 {
                        let at = first(self, f);
                        err(
                            self,
                            format!(
                                "a light graph has no `{what}`: it writes `light()` and `ambient()` only"
                            ),
                            Some("a material uses the light with `model: Graph(\"path\")`".into()),
                            at,
                        );
                    }
                }
                self.light_outputs(&Lights::Own, light, ambient, &first, &mut err);
            }
            Kind::Subgraph { outputs, .. } => {
                for (n, what, f) in [
                    (
                        surface,
                        "SurfaceOutput",
                        (|o: &Op| matches!(o, Op::SurfaceOutput)) as fn(&Op) -> bool,
                    ),
                    (vertex, "VertexOutput", |o: &Op| {
                        matches!(o, Op::VertexOutput)
                    }),
                    (light, "LightOutput", |o: &Op| matches!(o, Op::LightOutput)),
                    (ambient, "AmbientOutput", |o: &Op| {
                        matches!(o, Op::AmbientOutput)
                    }),
                ] {
                    if n > 0 {
                        let at = first(self, f);
                        err(
                            self,
                            format!("a subgraph has no `{what}`: its outputs are `SubOutput` nodes"),
                            Some("a subgraph is a function; the graph that calls it has the output nodes".into()),
                            at,
                        );
                    }
                }
                let _ = sub;
                for o in outputs {
                    let nodes: Vec<&Node> = self
                        .g
                        .nodes
                        .iter()
                        .filter(|n| matches!(&n.op, Op::SubOutput(x) if *x == o.name))
                        .collect();
                    if nodes.len() != 1 {
                        let at = nodes.first().map(|n| (n.id.clone(), n.src));
                        err(
                            self,
                            format!(
                                "the subgraph declares the output `{}` and needs exactly one `SubOutput(\"{}\")`, found {}",
                                o.name,
                                o.name,
                                nodes.len()
                            ),
                            Some("add a `SubOutput` node for it and connect `v`".into()),
                            at,
                        );
                    }
                }
                let names: Vec<&str> = outputs.iter().map(|o| o.name.as_str()).collect();
                for n in &self.g.nodes {
                    if let Op::SubOutput(x) = &n.op
                        && !names.contains(&x.as_str())
                    {
                        let d = GraphDiagnostic::error(
                            code::SUBGRAPH,
                            format!("`SubOutput(\"{x}\")` is not an output of this subgraph"),
                        )
                        .on_node(&n.id, n.src)
                        .help(suggestion(
                            x,
                            names.iter().copied(),
                            "outputs",
                        ));
                        self.diags.push(d);
                    }
                }
            }
            Kind::Post => {
                let n = count(self, |o| matches!(o, Op::PostOutput));
                if n != 1 {
                    let at = first(self, |o| matches!(o, Op::PostOutput));
                    err(
                        self,
                        format!("a post graph needs exactly one `PostOutput`, found {n}"),
                        Some("add a `PostOutput` node and connect `color`".into()),
                        at,
                    );
                }
            }
            Kind::Particle { layout, attributes } => {
                for (what, f) in [
                    (
                        "SpawnOutput",
                        (|o: &Op| matches!(o, Op::SpawnOutput)) as fn(&Op) -> bool,
                    ),
                    ("UpdateOutput", |o: &Op| matches!(o, Op::UpdateOutput)),
                ] {
                    let n = count(self, f);
                    if n != 1 {
                        let at = first(self, f);
                        err(
                            self,
                            format!("a particle graph needs exactly one `{what}`, found {n}"),
                            Some(format!(
                                "add a `{what}` node: an unconnected attribute port keeps the particle's value"
                            )),
                            at,
                        );
                    }
                }
                if attributes.is_empty() {
                    err(
                        self,
                        "the particle graph declares no attributes".into(),
                        Some("list the host's layout in `kind: Particle(attributes: [(name: \"pos\", ty: Vec3), ..])`; the editor fills it from the registered module".into()),
                        None,
                    );
                }
                let mut seen: Vec<&str> = Vec::new();
                for a in attributes {
                    if !super::names::is_ident(&a.name) {
                        err(
                            self,
                            format!("the attribute name `{}` is not a WESL identifier", a.name),
                            Some("it is a field of the layout's struct".into()),
                            None,
                        );
                    }
                    if seen.contains(&a.name.as_str()) {
                        err(
                            self,
                            format!("the attribute `{}` is declared twice", a.name),
                            None,
                            None,
                        );
                    }
                    seen.push(&a.name);
                    if a.ty.is_texture() || a.ty.width().is_none() || matches!(a.ty, Ty::Mat(_)) {
                        err(
                            self,
                            format!(
                                "the attribute `{}` is a `{}`: an attribute is a scalar or a vector",
                                a.name,
                                show(a.ty)
                            ),
                            None,
                            None,
                        );
                    }
                }
                if let Some(l) = layout
                    && !(l.contains("::") && l.split("::").all(super::names::is_ident))
                {
                    err(
                        self,
                        format!("`layout: \"{l}\"` is not a WESL path"),
                        Some("write the path of the layout's struct: `prism_generated::ember::Ember`".into()),
                        None,
                    );
                }
            }
        }
    }

    /// Nodes that belong to another kind of graph: `PostOutput` in a surface graph, a
    /// `SurfaceOutput` in a post graph, ..
    fn foreign_ops(&mut self) {
        let kind = self.g.kind.clone();
        for i in 0..self.nodes.len() {
            let n = self.nodes[i].n;
            let op = &n.op;
            let (belongs, bad) = match &kind {
                Kind::Surface | Kind::Light | Kind::Subgraph { .. } => (
                    "a post or a particle graph",
                    op.is_post() || op.is_particle(),
                ),
                Kind::Post => (
                    "a surface, light or particle graph",
                    op.is_particle()
                        || matches!(
                            op,
                            Op::SurfaceOutput
                                | Op::VertexOutput
                                | Op::LightOutput
                                | Op::AmbientOutput
                                | Op::SurfaceValue(_)
                                | Op::LightInput(_)
                                | Op::AmbientInput(_)
                                | Op::Varying
                                | Op::SubInput(_)
                                | Op::SubOutput(_)
                        ),
                ),
                Kind::Particle { .. } => (
                    "a surface, light or post graph",
                    op.is_post()
                        || matches!(
                            op,
                            Op::SurfaceOutput
                                | Op::VertexOutput
                                | Op::LightOutput
                                | Op::AmbientOutput
                                | Op::SurfaceValue(_)
                                | Op::LightInput(_)
                                | Op::AmbientInput(_)
                                | Op::Varying
                                | Op::SubInput(_)
                                | Op::SubOutput(_)
                        ),
                ),
            };
            if bad {
                self.diags.push(
                    self.node_diag(
                        i,
                        code::CONTRACT,
                        format!(
                            "`{}` belongs to {belongs}, not to a `kind: {}` graph",
                            op.name(),
                            kind.name()
                        ),
                    )
                    .help(match &kind {
                        Kind::Post => "a post graph reads `Input`, `Property` and the `bevy_prism::scene` nodes and ends in `PostOutput`",
                        Kind::Particle { .. } => "a particle graph reads `Input`, `Attribute`, `Property`, `Curve` and `Gradient` and ends in `SpawnOutput` and `UpdateOutput`",
                        _ => "`PostOutput`, `SpawnOutput`, `UpdateOutput`, `Attribute`, `Curve`, `Gradient` and `PlayerParam` are the post and particle targets (a typed host)",
                    }),
                );
                self.nodes[i].ok = false;
            }
        }
    }

    fn light_outputs(
        &mut self,
        lights: &Lights,
        light: usize,
        ambient: usize,
        first: &dyn FirstOf<'a>,
        err: &mut dyn ReportStructure<'a>,
    ) {
        let l_at = first(self, |o| matches!(o, Op::LightOutput));
        let a_at = first(self, |o| matches!(o, Op::AmbientOutput));
        match lights {
            Lights::Own => {
                if light != 1 {
                    err(
                        self,
                        format!("`model: Graph` needs exactly one `LightOutput`, found {light}"),
                        Some("add a `LightOutput` node and connect `radiance`; or choose another model (`Lit`, `Toon`, ..), or share a light with `model: Graph(\"path\")`".into()),
                        l_at,
                    );
                }
                if ambient > 1 {
                    err(
                        self,
                        format!("a graph has at most one `AmbientOutput`, found {ambient}"),
                        None,
                        a_at,
                    );
                }
            }
            Lights::Shared(path) => {
                for (n, what, at) in [
                    (light, "LightOutput", l_at),
                    (ambient, "AmbientOutput", a_at),
                ] {
                    if n > 0 {
                        err(
                            self,
                            format!("the graph has its own `{what}` and also `model: Graph(\"{path}\")`"),
                            Some("keep one: the light graph is shared by several materials, an own chain is private to this one (`model: Graph`)".into()),
                            at,
                        );
                    }
                }
            }
            Lights::Off(model) => {
                for (n, what, at) in [
                    (light, "LightOutput", l_at),
                    (ambient, "AmbientOutput", a_at),
                ] {
                    if n > 0
                        && let Some((id, src)) = at
                    {
                        self.diags.push(
                            GraphDiagnostic::warning(
                                code::CONTRACT,
                                format!("`{what}` is ignored: `settings.model` is `{model}`"),
                            )
                            .on_node(&id, src)
                            .help("set `model: Graph` to write the light as nodes"),
                        );
                    }
                }
            }
        }
    }

    fn deps(&self, i: usize) -> Vec<usize> {
        let mut v = Vec::new();
        for p in &self.nodes[i].n.inputs.0 {
            if let Wire::From(s, _) = &p.wire
                && let Some(&j) = self.index.get(s.as_str())
                && !v.contains(&j)
            {
                v.push(j);
            }
        }
        v
    }

    fn cycles(&mut self) {
        // Iterative DFS over every node, in id order, so the report does not depend on the file.
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        order.sort_by(|a, b| self.nodes[*a].n.id.cmp(&self.nodes[*b].n.id));
        let mut state = vec![0u8; self.nodes.len()]; // 0 new, 1 on the stack, 2 done
        let mut found: Vec<Vec<usize>> = Vec::new();
        for &root in &order {
            if state[root] != 0 {
                continue;
            }
            let mut stack: Vec<(usize, Vec<usize>, usize)> = vec![(root, self.deps(root), 0)];
            state[root] = 1;
            while let Some((node, deps, k)) = stack.last_mut() {
                if *k < deps.len() {
                    let next = deps[*k];
                    *k += 1;
                    match state[next] {
                        0 => {
                            state[next] = 1;
                            let d = self.deps(next);
                            stack.push((next, d, 0));
                        }
                        1 => {
                            let at = stack.iter().position(|(n, _, _)| *n == next).unwrap_or(0);
                            found.push(stack[at..].iter().map(|(n, _, _)| *n).collect());
                        }
                        _ => {}
                    }
                } else {
                    state[*node] = 2;
                    stack.pop();
                }
            }
        }
        for cyc in found {
            let ids: Vec<&str> = cyc.iter().map(|i| self.nodes[*i].n.id.as_str()).collect();
            let mut chain = ids.join(" -> ");
            chain.push_str(" -> ");
            chain.push_str(ids[0]);
            let first = cyc[0];
            for &i in &cyc {
                self.nodes[i].ok = false;
            }
            self.diags.push(
                self.node_diag(first, code::CYCLE, format!("wire cycle: {chain}"))
                    .help("a graph is a DAG: break the cycle by removing one of these wires"),
            );
        }
    }

    // ----- Liveness -----

    /// The nodes reachable from `roots` along input wires, producers first. A `Varying` is a leaf
    /// (its input belongs to the vertex chain), so it is visited but not entered.
    pub(crate) fn post_order(&self, roots: &[usize], through_varying: bool) -> Vec<usize> {
        let mut seen = vec![false; self.nodes.len()];
        let mut out = Vec::new();
        for &r in roots {
            self.visit(r, &mut seen, &mut out, through_varying);
        }
        out
    }

    fn visit(&self, i: usize, seen: &mut [bool], out: &mut Vec<usize>, through: bool) {
        if seen[i] {
            return;
        }
        seen[i] = true;
        let n = &self.nodes[i];
        if matches!(n.n.op, Op::Varying) && !through {
            out.push(i);
            return;
        }
        // Declared port order: the schedule does not depend on the file.
        for d in &n.decls {
            if let Some(p) = n.n.inputs.get(&d.name)
                && let Wire::From(s, _) = &p.wire
                && let Some(&j) = self.index.get(s.as_str())
            {
                self.visit(j, seen, out, through);
            }
        }
        out.push(i);
    }

    pub(crate) fn find_op(&self, f: impl Fn(&Op) -> bool) -> Option<usize> {
        (0..self.nodes.len()).find(|&i| f(&self.nodes[i].n.op))
    }

    // ----- Types (pass 3) -----

    /// Types every node of `order` (producers first).
    pub(crate) fn types(&mut self, order: &[usize]) {
        for &i in order {
            if self.nodes[i].ok {
                self.type_node(i);
            }
        }
    }

    fn property(&self, name: &str) -> Option<&'a Property> {
        self.g.properties.iter().find(|p| p.name() == name)
    }

    /// Resolves the wire of port `k` of node `i`.
    fn source(&mut self, i: usize, k: usize) -> Result<Option<Source>, ()> {
        let n = self.nodes[i].n;
        let name = self.nodes[i].decls[k].name.clone();
        let Some(p) = n.inputs.get(&name) else {
            return Ok(None);
        };
        match &p.wire {
            Wire::Const(l) => {
                if !l.is_finite() {
                    self.diags.push(self.port_diag(
                        i,
                        &name,
                        code::TYPE,
                        "a constant must be finite (WGSL has no literal for `inf` or `NaN`)".into(),
                    ));
                    return Err(());
                }
                Ok(Some(Source::Lit(l.clone())))
            }
            Wire::From(s, port) => {
                let Some(&j) = self.index.get(s.as_str()) else {
                    return Err(()); // reported by `structure`
                };
                if !self.nodes[j].ok {
                    return Err(()); // already reported on the source
                }
                let src_node = self.nodes[j].n;
                let outs = &self.nodes[j].outs;
                if outs.is_empty() {
                    self.diags.push(self.port_diag(
                        i,
                        &name,
                        code::INPUT,
                        format!(
                            "`{}` is wired from `{s}`, which is an output node and has no value",
                            n.id
                        ),
                    ));
                    return Err(());
                }
                let out = match port {
                    Some(pn) => match outs.iter().position(|o| &o.name == pn) {
                        Some(o) => o,
                        None => {
                            let names: Vec<&str> = outs.iter().map(|o| o.name.as_str()).collect();
                            self.diags.push(
                                self.port_diag(
                                    i,
                                    &name,
                                    code::INPUT,
                                    format!(
                                        "node `{}` has no output `{pn}` (`{}`.{name} is wired from it)",
                                        src_node.id, n.id
                                    ),
                                )
                                .help(suggestion(pn, names.iter().copied(), "outputs")),
                            );
                            return Err(());
                        }
                    },
                    None => match self.nodes[j].default_out {
                        Some(o) => o,
                        None => {
                            let names: Vec<&str> = outs.iter().map(|o| o.name.as_str()).collect();
                            self.diags.push(
                                self.port_diag(
                                    i,
                                    &name,
                                    code::INPUT,
                                    format!(
                                        "node `{}` has several outputs; name one in `From(\"{}\", \"port\")`",
                                        src_node.id, src_node.id
                                    ),
                                )
                                .help(format!("outputs: {}", names.join(", "))),
                            );
                            return Err(());
                        }
                    },
                };
                Ok(Some(Source::Node {
                    src: j,
                    out,
                    ty: outs[out].ty,
                }))
            }
        }
    }

    fn set_outs(&mut self, i: usize, outs: Vec<OutDecl>, default_out: Option<usize>) {
        self.nodes[i].outs = outs;
        self.nodes[i].default_out = default_out;
    }

    fn single(&mut self, i: usize, ty: Ty) {
        self.set_outs(
            i,
            vec![OutDecl {
                name: "out".into(),
                ty,
                member: None,
            }],
            Some(0),
        );
    }

    fn fail(&mut self, i: usize) {
        self.nodes[i].ok = false;
    }

    fn type_node(&mut self, i: usize) {
        let n = self.nodes[i].n;
        let title = op_title(&n.op);
        let decls = self.nodes[i].decls.clone();
        // Resolve every connected port.
        let mut srcs: Vec<Option<Source>> = Vec::with_capacity(decls.len());
        let mut failed = false;
        for k in 0..decls.len() {
            match self.source(i, k) {
                Ok(s) => srcs.push(s),
                Err(()) => {
                    srcs.push(None);
                    failed = true;
                }
            }
        }
        if failed {
            self.fail(i);
            return;
        }

        // `Mul` over a matrix: matrix * vector, vector * matrix, matrix * matrix, matrix * scalar.
        if matches!(n.op, Op::Mul) && srcs.iter().flatten().any(|s| matches!(s.ty(), Ty::Mat(_))) {
            self.type_matrix_mul(i, &decls, &srcs);
            return;
        }

        // The polymorphic T: the widest float scalar or vector among the connected ports.
        let mut width = 1u8;
        let mut t_err = false;
        for (d, s) in decls.iter().zip(&srcs) {
            let (Some(s), PK::Arith | PK::T | PK::TOrScalar) = (s, d.kind) else {
                continue;
            };
            let ty = s.ty();
            let numeric = ty.width().is_some()
                && matches!(ty.scalar(), Some(Scalar::F32 | Scalar::I32 | Scalar::U32));
            if !numeric {
                self.diags.push(
                    self.port_diag(
                        i,
                        &d.name,
                        code::TYPE,
                        format!(
                            "`{title}` input `{}` takes `f32` or a float vector, but is connected to a `{}`",
                            d.name,
                            show(ty)
                        ),
                    )
                    .help(match ty {
                        Ty::Texture(dim) => format!(
                            "sample the texture first (`{}`)",
                            match dim {
                                crate::ty::Dim::D2 => "SampleTexture2d",
                                crate::ty::Dim::D3 => "SampleTexture3d",
                                crate::ty::Dim::Cube => "SampleTextureCube",
                                crate::ty::Dim::D2Array => "SampleTexture2dArray",
                            }
                        ),
                        Ty::Mat(_) => "only `Mul` takes a matrix operand; `Transpose`, `Determinant` and `SplitMatrix` work on matrices, and `Mul` multiplies them".to_string(),
                        _ => "use `Select` to turn a bool into a number".to_string(),
                    }),
                );
                t_err = true;
                continue;
            }
            let w = ty.width().unwrap_or(1);
            if w > 1 && width > 1 && w != width {
                self.diags.push(
                    self.port_diag(
                        i,
                        &d.name,
                        code::TYPE,
                        format!(
                            "`{title}` mixes `vec{width}` and `vec{w}` inputs; input `{}` is a `vec{w}`",
                            d.name
                        ),
                    )
                    .help("truncate one of them on purpose (`Swizzle`)"),
                );
                t_err = true;
            }
            width = width.max(w);
        }
        if t_err {
            self.fail(i);
            return;
        }
        self.nodes[i].width = width;

        // Convert each connected port into its target type, or fill in its default.
        let mut args = Vec::with_capacity(decls.len());
        let mut bad = false;
        let t_ty = Ty::float(width);
        for (d, s) in decls.iter().zip(&srcs) {
            let src_ty = match s {
                Some(s) => s.ty(),
                None => match &d.default {
                    Some(l) => l.ty(),
                    None => {
                        if !d.optional {
                            self.diags.push(
                                self.node_diag(
                                    i,
                                    code::INPUT,
                                    format!(
                                        "input `{}` of `{title}` is not connected and has no default",
                                        d.name
                                    ),
                                )
                                .help(format!("connect `{}` or give it a `Const(..)`", d.name)),
                            );
                            bad = true;
                        }
                        args.push(Arg::None);
                        continue;
                    }
                },
            };
            let target = match d.kind {
                PK::Arith => Ty::float(src_ty.width().unwrap_or(1)),
                PK::T => t_ty,
                PK::TOrScalar => {
                    if src_ty.width() == Some(1) {
                        Ty::F32
                    } else {
                        t_ty
                    }
                }
                PK::Fixed(t) => t,
                PK::Any => src_ty,
            };
            let conv = if matches!(d.kind, PK::Arith) && src_ty.width().unwrap_or(1) > 1 {
                // An operand keeps its own width (a scalar goes with a vector in WGSL).
                convert(src_ty, Ty::float(src_ty.width().unwrap_or(1)))
            } else if matches!(d.kind, PK::Arith) {
                convert(src_ty, Ty::F32)
            } else {
                convert(src_ty, target)
            };
            let conv = match conv {
                Ok(c) => c,
                Err(e) => {
                    let expected = match d.kind {
                        PK::T | PK::TOrScalar | PK::Arith if width > 1 => {
                            format!("`f32` or `{}`", t_ty.wgsl())
                        }
                        PK::T | PK::TOrScalar | PK::Arith => "`f32`".to_string(),
                        _ => format!("`{}`", show(target)),
                    };
                    let mut diag = self.port_diag(
                        i,
                        &d.name,
                        code::TYPE,
                        format!(
                            "`{title}` input `{}` takes {expected}, but is connected to a `{}`",
                            d.name,
                            show(src_ty)
                        ),
                    );
                    if let Some(h) = e.help {
                        diag = diag.help(h);
                    }
                    self.diags.push(diag);
                    bad = true;
                    args.push(Arg::None);
                    continue;
                }
            };
            args.push(match s {
                Some(Source::Node { src, out, .. }) => Arg::Wire {
                    src: *src,
                    out: *out,
                    conv,
                },
                Some(Source::Lit(l)) => Arg::Lit {
                    lit: l.clone(),
                    conv,
                },
                None => Arg::Lit {
                    lit: d.default.clone().expect("checked above"),
                    conv,
                },
            });
        }
        if bad {
            self.fail(i);
            return;
        }
        self.nodes[i].args = args;
        let tys: Vec<Option<Ty>> = srcs.iter().map(|s| s.as_ref().map(Source::ty)).collect();
        self.outputs(i, &decls, &tys);
    }

    /// `Mul` with a matrix operand. No implicit conversion: the sizes must agree.
    fn type_matrix_mul(&mut self, i: usize, decls: &[PortDecl], srcs: &[Option<Source>]) {
        let ty_of = |d: &PortDecl, s: &Option<Source>| match s {
            Some(s) => s.ty(),
            None => d.default.as_ref().map_or(Ty::F32, Lit::ty),
        };
        let (a, b) = (ty_of(&decls[0], &srcs[0]), ty_of(&decls[1], &srcs[1]));
        let out = match (a, b) {
            (Ty::Mat(n), Ty::Mat(m)) if n == m => Some(Ty::Mat(n)),
            (Ty::Mat(n), Ty::Vec(k, Scalar::F32)) | (Ty::Vec(k, Scalar::F32), Ty::Mat(n))
                if n == k =>
            {
                Some(Ty::float(n))
            }
            (Ty::Mat(n), Ty::F32) | (Ty::F32, Ty::Mat(n)) => Some(Ty::Mat(n)),
            _ => None,
        };
        let Some(out) = out else {
            let msg = format!("`Mul` cannot multiply a `{}` by a `{}`", show(a), show(b));
            let help = match (a, b) {
                (Ty::Mat(n), Ty::Vec(..)) | (Ty::Vec(..), Ty::Mat(n)) => format!(
                    "a `mat{n}x{n}<f32>` multiplies a `vec{n}<f32>`: truncate (`Swizzle`) or extend (`Combine`, `Append`) the vector"
                ),
                (Ty::Mat(_), Ty::Mat(_)) => "both matrices must have the same size".to_string(),
                _ => "a matrix goes with a matrix of its size, a vector of its size or an `f32`"
                    .to_string(),
            };
            let bad = if matches!(a, Ty::Mat(_)) { "b" } else { "a" };
            self.diags
                .push(self.port_diag(i, bad, code::TYPE, msg).help(help));
            self.fail(i);
            return;
        };
        let args = decls
            .iter()
            .zip(srcs)
            .map(|(d, s)| match s {
                Some(Source::Node { src, out, .. }) => Arg::Wire {
                    src: *src,
                    out: *out,
                    conv: Conv::NONE,
                },
                Some(Source::Lit(l)) => Arg::Lit {
                    lit: l.clone(),
                    conv: Conv::NONE,
                },
                None => Arg::Lit {
                    lit: d.default.clone().unwrap_or(Lit::F32(1.0)),
                    conv: Conv::NONE,
                },
            })
            .collect();
        self.nodes[i].args = args;
        self.single(i, out);
    }

    /// The output ports and types of node `i`.
    fn outputs(&mut self, i: usize, decls: &[PortDecl], tys: &[Option<Ty>]) {
        let n = self.nodes[i].n;
        let width = self.nodes[i].width;
        let t_ty = Ty::float(width);
        match ops::out_rule(&n.op) {
            OutRule::T => {
                // `Select` also needs a bool condition of the right shape.
                if matches!(n.op, Op::Select) {
                    let cond = tys.get(2).copied().flatten();
                    let ok = match cond {
                        Some(c) => {
                            c.scalar() == Some(Scalar::Bool)
                                && (c.width() == Some(1) || c.width() == Some(width))
                        }
                        None => false,
                    };
                    if !ok {
                        let msg = match cond {
                            None => "input `cond` of `Select` is not connected".to_string(),
                            Some(c) => format!(
                                "`Select` input `cond` takes `bool` or a bool vector of the same width, but is connected to a `{}`",
                                show(c)
                            ),
                        };
                        self.diags.push(
                            self.port_diag(i, "cond", code::TYPE, msg)
                                .help("compare two values first (`Compare`)"),
                        );
                        self.fail(i);
                        return;
                    }
                }
                self.single(i, t_ty);
            }
            OutRule::F32 => self.single(i, Ty::F32),
            OutRule::BoolT => self.single(i, Ty::Vec(width, Scalar::Bool).norm()),
            OutRule::IntT => self.single(i, Ty::Vec(width, Scalar::I32).norm()),
            OutRule::Custom => self.custom_outputs(i, decls, tys),
        }
    }

    fn custom_outputs(&mut self, i: usize, decls: &[PortDecl], tys: &[Option<Ty>]) {
        let n = self.nodes[i].n;
        let host = self.g.host.is_some();
        match &n.op {
            Op::Input(f) => {
                let (ty, what, names): (Option<Ty>, &str, Vec<&str>) = match &self.g.kind {
                    Kind::Post => (
                        contract::field(contract::POST_INPUT, f),
                        "`PostInput`",
                        contract::names(contract::POST_INPUT),
                    ),
                    Kind::Particle { .. } => (
                        contract::field(contract::SPAWN_INPUT, f)
                            .or_else(|| contract::field(contract::UPDATE_INPUT, f)),
                        "`SpawnInput` or `UpdateInput`",
                        contract::names(contract::SPAWN_INPUT)
                            .into_iter()
                            .chain(contract::names(contract::UPDATE_INPUT))
                            .collect(),
                    ),
                    _ => (
                        contract::field(SURFACE_INPUT, f)
                            .or_else(|| contract::field(VERTEX_INPUT, f)),
                        "`SurfaceInput` or `VertexInput`",
                        contract::names(SURFACE_INPUT)
                            .into_iter()
                            .chain(contract::names(VERTEX_INPUT))
                            .collect(),
                    ),
                };
                match ty {
                    Some(t) => self.single(i, t),
                    None => {
                        let mut all: Vec<&str> = ids(names);
                        all.dedup();
                        self.diags.push(
                            self.node_diag(
                                i,
                                code::INPUT,
                                format!("`{f}` is not a field of {what}"),
                            )
                            .help(suggestion(
                                f,
                                all.iter().copied(),
                                "fields",
                            )),
                        );
                        self.fail(i);
                    }
                }
            }
            Op::Const(l) => {
                if !l.is_finite() {
                    self.diags.push(self.node_diag(
                        i,
                        code::TYPE,
                        "a constant must be finite (WGSL has no literal for `inf` or `NaN`)".into(),
                    ));
                    self.fail(i);
                    return;
                }
                self.single(i, l.ty());
            }
            Op::Property(name) => self.property_outputs(i, name, host),
            Op::Swizzle(mask) => {
                let src = tys[0].expect("`v` is connected: Any ports are required");
                match swizzle_ty(src, mask) {
                    Ok(t) => self.single(i, t),
                    Err(m) => {
                        let mut d = self.node_diag(i, code::TYPE, m).help(
                            "the mask uses `xyzw` or `rgba` (not both), within the vector's width",
                        );
                        if let Some(better) = crate::diag::suggest_swizzle(mask, src.width()) {
                            d = d
                                .help(format!(
                                    "use `{better}`, or any of x, y, z, w within the vector's width"
                                ))
                                .suggest(crate::diag::Suggest::Swizzle(better));
                        }
                        self.diags.push(d);
                        self.fail(i);
                    }
                }
            }
            Op::Combine => {
                // The width is the highest connected port, at least two.
                let mut w = 2u8;
                for (k, d) in decls.iter().enumerate() {
                    if tys[k].is_some() {
                        w = w.max(k as u8 + 1);
                    }
                    let _ = d;
                }
                // Unconnected ports below the highest take their default.
                for k in 0..w as usize {
                    if matches!(self.nodes[i].args[k], Arg::None) {
                        self.nodes[i].args[k] = Arg::Lit {
                            lit: Lit::F32(0.0),
                            conv: Conv::NONE,
                        };
                    }
                }
                self.nodes[i].args.truncate(w as usize);
                self.nodes[i].decls.truncate(w as usize);
                self.single(i, Ty::float(w));
            }
            Op::Split => {
                let src = tys[0].expect("`v` is connected");
                match (src.width(), src.scalar()) {
                    (Some(w @ 2..=4), Some(s)) if !matches!(src, Ty::Mat(_)) => {
                        let comp = ["x", "y", "z", "w"];
                        let outs = (0..w as usize)
                            .map(|c| OutDecl {
                                name: comp[c].into(),
                                ty: Ty::Scalar(s),
                                member: Some(comp[c].into()),
                            })
                            .collect();
                        self.set_outs(i, outs, None);
                    }
                    _ => {
                        self.diags.push(self.port_diag(
                            i,
                            "v",
                            code::TYPE,
                            format!(
                                "`Split` input `v` takes a vector, but is connected to a `{}`",
                                show(src)
                            ),
                        ));
                        self.fail(i);
                    }
                }
            }
            Op::Cast(target) => {
                let src = tys[0].expect("`v` is connected");
                let ok = src.width().is_some()
                    && target.width() == src.width()
                    && !matches!(src, Ty::Mat(_))
                    && !matches!(target, Ty::Mat(_) | Ty::Color);
                if ok {
                    self.single(i, *target);
                } else {
                    self.diags.push(
                        self.node_diag(
                            i,
                            code::TYPE,
                            format!(
                                "`Cast({})` cannot convert a `{}`: it changes the scalar kind of a value of the same width",
                                target.name(),
                                show(src)
                            ),
                        )
                        .help("`Cast(F32)` on a `vec3<i32>` gives a `vec3<f32>`"),
                    );
                    self.fail(i);
                }
            }
            o if o.sample().is_some() => self.single(i, Ty::VEC4),
            Op::StaticSwitch(cond) => self.switch_outputs(i, cond, tys),
            Op::Varying => {
                let src = tys[0].expect("`v` is connected");
                let ok = src.width().is_some()
                    && matches!(src.scalar(), Some(Scalar::F32 | Scalar::I32 | Scalar::U32))
                    && !matches!(src, Ty::Mat(_));
                if ok {
                    self.single(i, src);
                } else {
                    self.diags.push(
                        self.port_diag(
                            i,
                            "v",
                            code::TYPE,
                            format!(
                                "a `Varying` carries a scalar or vector of `f32`, `i32` or `u32`, but input `v` is a `{}`",
                                show(src)
                            ),
                        )
                        .help("integers are interpolated flat"),
                    );
                    self.fail(i);
                }
            }
            Op::Reroute => {
                let src = tys[0].expect("`v` is connected");
                self.single(i, src);
            }
            Op::Call(path) => {
                let sig = self.lib.get(path).expect("ports() found it");
                let outs = sig
                    .outputs
                    .iter()
                    .map(|o| OutDecl {
                        name: o.name.clone(),
                        ty: o.ty,
                        member: o.member.clone(),
                    })
                    .collect::<Vec<_>>();
                let default = (outs.len() == 1).then_some(0);
                self.set_outs(i, outs, default);
            }
            Op::Expression(_, ty) => self.single(i, *ty),
            Op::Cross => self.single(i, Ty::VEC3),
            Op::Pi | Op::Tau | Op::E | Op::Golden | Op::Time | Op::SinTime => {
                self.single(i, Ty::F32)
            }
            Op::ViewDirection => self.single(i, Ty::VEC3),
            Op::ScreenPosition => self.single(i, Ty::VEC2),
            Op::Transpose | Op::Determinant | Op::SplitMatrix => {
                let src = tys[0].expect("`m` is connected");
                match src {
                    Ty::Mat(m) => match &n.op {
                        Op::Transpose => self.single(i, src),
                        Op::Determinant => self.single(i, Ty::F32),
                        _ => {
                            let outs = (0..m as usize)
                                .map(|c| OutDecl {
                                    name: format!("c{c}"),
                                    ty: Ty::float(m),
                                    member: Some(format!("[{c}]")),
                                })
                                .collect();
                            self.set_outs(i, outs, None);
                        }
                    },
                    _ => {
                        self.diags.push(
                            self.port_diag(
                                i,
                                "m",
                                code::TYPE,
                                format!(
                                    "`{}` input `m` takes a matrix, but is connected to a `{}`",
                                    n.op.name(),
                                    show(src)
                                ),
                            )
                            .help("a matrix comes from `MakeMatrix`, a `Property` or a `Const`-free source such as `Input(\"world_from_local\")`"),
                        );
                        self.fail(i);
                    }
                }
            }
            Op::MakeMatrix => {
                // The size is the highest connected column; every column below it must be there
                // and a `vecN<f32>` of that size.
                let highest = (0..4).rev().find(|k| tys[*k].is_some());
                let Some(h) = highest else {
                    self.diags.push(
                        self.node_diag(
                            i,
                            code::INPUT,
                            "`MakeMatrix` needs its columns `c0`, `c1`, ..".into(),
                        )
                        .help("connect two to four vectors of the same size"),
                    );
                    self.fail(i);
                    return;
                };
                let size = (h as u8 + 1).max(2);
                let want = Ty::float(size);
                let mut ok = true;
                for (k, ty) in tys.iter().enumerate().take(size as usize) {
                    let name = format!("c{k}");
                    match *ty {
                        Some(t) if t == want => {}
                        Some(t) => {
                            self.diags.push(
                                self.port_diag(
                                    i,
                                    &name,
                                    code::TYPE,
                                    format!(
                                        "`MakeMatrix` of {size} columns takes `{}` columns, but `{name}` is a `{}`",
                                        want.wgsl(),
                                        show(t)
                                    ),
                                )
                                .help("every column is a vector as long as the matrix is wide"),
                            );
                            ok = false;
                        }
                        None => {
                            self.diags.push(self.node_diag(
                                i,
                                code::INPUT,
                                format!("`MakeMatrix` needs `{name}`: a matrix of {size} columns has columns `c0` to `c{}`", size - 1),
                            ));
                            ok = false;
                        }
                    }
                }
                if !ok {
                    self.fail(i);
                    return;
                }
                self.nodes[i].args.truncate(size as usize);
                self.nodes[i].decls.truncate(size as usize);
                self.single(i, Ty::Mat(size));
            }
            Op::Append => {
                let src = tys[0].expect("`a` is connected");
                match (src.width(), src.scalar()) {
                    (Some(w @ 1..=3), Some(Scalar::F32)) if !matches!(src, Ty::Mat(_)) => {
                        self.single(i, Ty::float(w + 1));
                    }
                    _ => {
                        self.diags.push(
                            self.port_diag(
                                i,
                                "a",
                                code::TYPE,
                                format!(
                                    "`Append` input `a` takes an `f32`, a `vec2<f32>` or a `vec3<f32>`, but is connected to a `{}`",
                                    show(src)
                                ),
                            )
                            .help("`Append` adds one component: a `vec4` is complete (use `Combine` to start over)"),
                        );
                        self.fail(i);
                    }
                }
            }
            Op::Bitcast(target) => {
                let src = tys[0].expect("`v` is connected");
                let numeric = |t: Ty| {
                    t.width().is_some()
                        && !matches!(t, Ty::Mat(_) | Ty::Color)
                        && matches!(t.scalar(), Some(Scalar::F32 | Scalar::I32 | Scalar::U32))
                };
                if numeric(src) && numeric(*target) && src.width() == target.width() {
                    self.single(i, *target);
                } else {
                    self.diags.push(
                        self.node_diag(
                            i,
                            code::TYPE,
                            format!(
                                "`Bitcast({})` cannot reinterpret a `{}`: it keeps the width and the 32 bits of `f32`, `i32` and `u32`",
                                target.name(),
                                show(src)
                            ),
                        )
                        .help("`Bitcast(U32)` on an `f32` gives its bits; `Cast` converts the value"),
                    );
                    self.fail(i);
                }
            }
            Op::And | Op::Or | Op::Not | Op::Any | Op::All => {
                let boolean = |t: Ty| t.scalar() == Some(Scalar::Bool) && t.width().is_some();
                let mut ok = true;
                for (k, d) in decls.iter().enumerate() {
                    let t = tys[k].expect("Any ports are connected");
                    if !boolean(t) {
                        self.diags.push(
                            self.port_diag(
                                i,
                                &d.name,
                                code::TYPE,
                                format!(
                                    "`{}` input `{}` takes a `bool` or a bool vector, but is connected to a `{}`",
                                    n.op.name(),
                                    d.name,
                                    show(t)
                                ),
                            )
                            .help("compare two values first (`Compare`)"),
                        );
                        ok = false;
                    }
                }
                if ok && decls.len() == 2 && tys[0] != tys[1] {
                    self.diags.push(
                        self.port_diag(
                            i,
                            "b",
                            code::TYPE,
                            format!(
                                "`{}` takes two values of one type, but `a` is a `{}` and `b` is a `{}`",
                                n.op.name(),
                                show(tys[0].expect("a")),
                                show(tys[1].expect("b"))
                            ),
                        )
                        .help("both are `bool`, or bool vectors of the same width"),
                    );
                    ok = false;
                }
                if !ok {
                    self.fail(i);
                    return;
                }
                let t = tys[0].expect("connected");
                match n.op {
                    Op::Any | Op::All => self.single(i, Ty::BOOL),
                    _ => self.single(i, t),
                }
            }
            Op::Transform(from, to, kind) => self.transform_outputs(i, *from, *to, *kind),
            Op::SurfaceOutput
            | Op::VertexOutput
            | Op::PostOutput
            | Op::SpawnOutput
            | Op::UpdateOutput => self.set_outs(i, Vec::new(), None),
            Op::Attribute(name) => match &self.g.kind {
                Kind::Particle { attributes, .. } => {
                    match attributes.iter().find(|a| &a.name == name) {
                        Some(a) => self.single(i, a.ty),
                        None => {
                            let names: Vec<&str> =
                                attributes.iter().map(|a| a.name.as_str()).collect();
                            self.diags.push(
                                self.node_diag(
                                    i,
                                    code::PROPERTY,
                                    format!("the layout has no attribute `{name}`"),
                                )
                                .help(suggestion(
                                    name,
                                    names.iter().copied(),
                                    "attributes",
                                )),
                            );
                            self.fail(i);
                        }
                    }
                }
                _ => self.fail(i),
            },
            Op::Curve(name) => match self.property(name) {
                Some(Property::Curve { ty, .. }) => self.single(i, *ty),
                other => {
                    let msg = match other {
                        Some(p) => format!("`{name}` is a {}, not a curve", p.kind_name()),
                        None => format!("the graph declares no curve `{name}`"),
                    };
                    let names: Vec<&str> = self
                        .g
                        .properties
                        .iter()
                        .filter(|p| matches!(p, Property::Curve { .. }))
                        .map(Property::name)
                        .collect();
                    self.diags
                        .push(self.node_diag(i, code::PROPERTY, msg).help(suggestion(
                            name,
                            names.iter().copied(),
                            "curves",
                        )));
                    self.fail(i);
                }
            },
            Op::Gradient(name) => match self.property(name) {
                Some(Property::Gradient { .. }) => self.single(i, Ty::VEC4),
                other => {
                    let msg = match other {
                        Some(p) => format!("`{name}` is a {}, not a gradient", p.kind_name()),
                        None => format!("the graph declares no gradient `{name}`"),
                    };
                    let names: Vec<&str> = self
                        .g
                        .properties
                        .iter()
                        .filter(|p| matches!(p, Property::Gradient { .. }))
                        .map(Property::name)
                        .collect();
                    self.diags
                        .push(self.node_diag(i, code::PROPERTY, msg).help(suggestion(
                            name,
                            names.iter().copied(),
                            "gradients",
                        )));
                    self.fail(i);
                }
            },
            Op::PlayerParam(name) => match self.property(name) {
                Some(Property::Param { ty, .. })
                    if matches!(*ty, Ty::F32 | Ty::VEC2 | Ty::VEC3 | Ty::VEC4 | Ty::Color) =>
                {
                    self.single(i, if *ty == Ty::Color { Ty::VEC4 } else { *ty })
                }
                other => {
                    let msg = match other {
                        Some(_) => format!(
                            "`{name}` cannot be bound per instance: only an `f32`, a vector or a color `Param` can"
                        ),
                        None => format!("the graph declares no param `{name}`"),
                    };
                    let names: Vec<&str> = self
                        .g
                        .properties
                        .iter()
                        .filter(|p| matches!(p, Property::Param { .. }))
                        .map(Property::name)
                        .collect();
                    self.diags
                        .push(self.node_diag(i, code::PROPERTY, msg).help(suggestion(
                            name,
                            names.iter().copied(),
                            "params",
                        )));
                    self.fail(i);
                }
            },
            Op::LightOutput | Op::AmbientOutput | Op::SubOutput(_) => {
                if let Op::SubOutput(name) = &n.op
                    && !matches!(&self.g.kind, Kind::Subgraph { outputs, .. }
                        if outputs.iter().any(|o| &o.name == name))
                {
                    // Reported by `structure`, or here when the graph is not a subgraph.
                    if !matches!(self.g.kind, Kind::Subgraph { .. }) {
                        self.diags.push(
                            self.node_diag(
                                i,
                                code::SUBGRAPH,
                                "`SubOutput` belongs to a graph of `kind: Subgraph`".into(),
                            )
                            .help("a subgraph declares its inputs and outputs in its `kind: Subgraph(inputs: [..], outputs: [..])`"),
                        );
                    }
                    self.fail(i);
                    return;
                }
                self.set_outs(i, Vec::new(), None)
            }
            Op::LightInput(f) => self.field_output(i, f, contract::LIGHT_INPUT, "LightInput"),
            Op::AmbientInput(f) => self.field_output(i, f, contract::AMBIENT_INPUT, "AmbientInput"),
            Op::SurfaceValue(f) => self.field_output(i, f, contract::SURFACE_OUTPUT, "Surface"),
            Op::SubInput(name) => match &self.g.kind {
                Kind::Subgraph { inputs, .. } => match inputs.iter().find(|p| &p.name == name) {
                    Some(p) => self.single(i, p.ty),
                    None => {
                        let names: Vec<&str> = inputs.iter().map(|p| p.name.as_str()).collect();
                        self.diags.push(
                            self.node_diag(
                                i,
                                code::SUBGRAPH,
                                format!("`{name}` is not an input of this subgraph"),
                            )
                            .help(suggestion(
                                name,
                                names.iter().copied(),
                                "inputs",
                            )),
                        );
                        self.fail(i);
                    }
                },
                _ => {
                    self.diags.push(
                        self.node_diag(
                            i,
                            code::SUBGRAPH,
                            "`SubInput` belongs to a graph of `kind: Subgraph`".into(),
                        )
                        .help("a graph that is not a subgraph reads its values with `Input`, `Property` and the other sources"),
                    );
                    self.fail(i);
                }
            },
            Op::Subgraph(path) => {
                let sub = self.store.get(path).expect("ports() found it");
                let Kind::Subgraph { outputs, .. } = &sub.kind else {
                    unreachable!("ports() checked the kind")
                };
                let single = outputs.len() == 1;
                let outs: Vec<OutDecl> = outputs
                    .iter()
                    .map(|o| OutDecl {
                        name: o.name.clone(),
                        ty: o.ty,
                        member: (!single).then(|| o.name.clone()),
                    })
                    .collect();
                if outs.is_empty() {
                    self.diags.push(
                        self.node_diag(
                            i,
                            code::SUBGRAPH,
                            format!("the subgraph `{path}` declares no output"),
                        )
                        .help("add an output to its `kind: Subgraph(inputs: [..], outputs: [..])`"),
                    );
                    self.fail(i);
                    return;
                }
                self.set_outs(i, outs, single.then_some(0));
            }
            other => unreachable!("{other:?} has a rule"),
        }
    }

    /// `LightInput("L")`, `AmbientInput("N")`, `SurfaceValue("base_color")`: a field of `l`, `a`
    /// or `s`.
    fn field_output(&mut self, i: usize, field: &str, table: &[(&'static str, Ty)], what: &str) {
        match contract::field(table, field) {
            Some(t) => self.single(i, t),
            None => {
                let names = contract::names(table);
                self.diags.push(
                    self.node_diag(
                        i,
                        code::INPUT,
                        format!("`{field}` is not a field of `{what}`"),
                    )
                    .help(suggestion(field, names.iter().copied(), "fields")),
                );
                self.fail(i);
            }
        }
    }

    /// `Transform(from, to, kind)`: which conversions the contract can write.
    fn transform_outputs(&mut self, i: usize, from: Space, to: Space, kind: XKind) {
        let has = |s: Space| from == s || to == s;
        let problem = if has(Space::Clip) && kind != XKind::Position {
            Some((
                "clip space holds positions only".to_string(),
                "use `Position`, or transform the direction to view space",
            ))
        } else if has(Space::Tangent) && kind == XKind::Position {
            Some((
                "a position has no tangent space: tangent space is for directions and normals"
                    .to_string(),
                "use `Direction` or `Normal`",
            ))
        } else if has(Space::Object) && has(Space::Tangent) {
            Some((
                "object space (the mesh matrix, `vertex()` only) and tangent space (the fragment's normal and tangent) never meet in one chain".to_string(),
                "go through world space in two nodes, one in each chain, joined by a `Varying`",
            ))
        } else {
            None
        };
        if let Some((why, help)) = problem {
            self.diags.push(
                self.node_diag(
                    i,
                    code::CONTRACT,
                    format!(
                        "`Transform({}, {}, {})`: {why}",
                        from.name(),
                        to.name(),
                        kind.name()
                    ),
                )
                .help(help),
            );
            self.fail(i);
            return;
        }
        self.single(
            i,
            if to == Space::Clip {
                Ty::VEC4
            } else {
                Ty::VEC3
            },
        );
    }

    fn property_outputs(&mut self, i: usize, name: &str, host: bool) {
        if matches!(self.g.kind, Kind::Subgraph { .. }) {
            self.diags.push(
                self.node_diag(
                    i,
                    code::SUBGRAPH,
                    format!("a subgraph is pure: `Property(\"{name}\")` reads the material's layout, which a subgraph does not have"),
                )
                .help("pass the value in through a `SubInput` (a texture is an input too: it becomes the texture and its sampler)"),
            );
            self.fail(i);
            return;
        }
        let Some(p) = self.property(name) else {
            let names: Vec<&str> = self.g.properties.iter().map(Property::name).collect();
            let mut help = suggestion(name, names.iter().copied(), "properties");
            if host {
                help.push_str(
                    "; with a host the graph declares the fields it reads under `properties:` (the host's layout is not visible to the compiler)",
                );
            }
            self.diags.push(
                self.node_diag(
                    i,
                    code::PROPERTY,
                    format!("the graph declares no property `{name}`"),
                )
                .help(help),
            );
            self.fail(i);
            return;
        };
        match p {
            Property::Param { ty: Ty::Color, .. } => {
                let outs = vec![
                    OutDecl {
                        name: "rgba".into(),
                        ty: Ty::VEC4,
                        member: None,
                    },
                    OutDecl {
                        name: "rgb".into(),
                        ty: Ty::VEC3,
                        member: Some("rgb".into()),
                    },
                    OutDecl {
                        name: "a".into(),
                        ty: Ty::F32,
                        member: Some("a".into()),
                    },
                ];
                self.set_outs(i, outs, Some(0));
            }
            Property::Param { ty, .. } | Property::Instance { ty, .. } => self.single(i, *ty),
            Property::Texture { dim, .. } => self.single(i, Ty::Texture(*dim)),
            Property::Curve { .. } | Property::Gradient { .. } => {
                let (what, op) = if matches!(p, Property::Curve { .. }) {
                    ("curve", "Curve")
                } else {
                    ("gradient", "Gradient")
                };
                self.diags.push(
                    self.node_diag(
                        i,
                        code::PROPERTY,
                        format!("`{name}` is a {what}: a table sampled at a point, not a value"),
                    )
                    .help(format!("sample it with a `{op}(\"{name}\")` node")),
                );
                self.fail(i);
            }
            Property::Variant { .. } => {
                self.diags.push(
                    self.node_diag(
                        i,
                        code::PROPERTY,
                        format!("`{name}` is a variant: a shader def, not a value"),
                    )
                    .help(format!(
                        "read it with a `StaticSwitch(\"{}\")`",
                        name.to_ascii_uppercase()
                    )),
                );
                self.fail(i);
            }
            Property::Global { fields, .. } => {
                if fields.is_empty() {
                    self.diags.push(
                        self.node_diag(
                            i,
                            code::PROPERTY,
                            format!("the global `{name}` declares no members"),
                        )
                        .help("the graph does not see the Rust struct: list what it reads, `Global(name: \"weather\", fields: [(name: \"wind_strength\", ty: F32)])`"),
                    );
                    self.fail(i);
                    return;
                }
                let outs = fields
                    .iter()
                    .map(|(n, t)| OutDecl {
                        name: n.clone(),
                        ty: *t,
                        member: Some(n.clone()),
                    })
                    .collect();
                self.set_outs(i, outs, None);
            }
        }
    }

    fn switch_outputs(&mut self, i: usize, cond: &str, tys: &[Option<Ty>]) {
        match Cond::parse(cond) {
            Ok(c) => self.nodes[i].cond = Some(c),
            Err(e) => {
                self.diags.push(
                    self.node_diag(
                        i,
                        code::NODE,
                        format!("`StaticSwitch(\"{cond}\")`: {e}"),
                    )
                    .help("a condition is shader defs with `!`, `&&` and `||`, for example `TRIPLANAR && !MOSSY`"),
                );
                self.fail(i);
                return;
            }
        }
        let (a, b) = (tys[0].expect("on"), tys[1].expect("off"));
        // Both branches fill one variable: equal types, or float values that splat up.
        let unified = if a == b {
            Some(a)
        } else if a.is_float() && b.is_float() && (a.width() == Some(1) || b.width() == Some(1)) {
            Some(Ty::float(a.width().max(b.width()).unwrap_or(1)))
        } else {
            None
        };
        let Some(t) = unified.filter(|t| t.width().is_some() || matches!(t, Ty::Mat(_))) else {
            self.diags.push(
                self.node_diag(
                    i,
                    code::TYPE,
                    format!(
                        "`StaticSwitch` branches have different types: `on` is a `{}`, `off` is a `{}`",
                        show(a),
                        show(b)
                    ),
                )
                .help("both branches must be the same type (or a scalar and a vector); textures cannot be switched"),
            );
            self.fail(i);
            return;
        };
        // Re-derive the conversions into the unified type.
        for (k, ty) in [(0usize, a), (1, b)] {
            let conv = convert(ty, t).unwrap_or(Conv::NONE);
            match &mut self.nodes[i].args[k] {
                Arg::Wire { conv: c, .. } | Arg::Lit { conv: c, .. } => *c = conv,
                Arg::None => {}
            }
        }
        self.single(i, t);
    }

    // ----- Static condition names -----

    /// Warns about a `StaticSwitch` over a def nobody defines (a typo would compile to `false`).
    pub(crate) fn check_defs(&mut self, live: &[usize]) {
        if self.g.host.is_some() {
            return; // the host's variants are not visible
        }
        let mut known: HashSet<String> = contract::STABLE_DEFS
            .iter()
            .map(|s| s.to_string())
            .collect();
        for p in &self.g.properties {
            match p {
                Property::Variant { name, values, .. } => {
                    known.insert(name.to_ascii_uppercase());
                    for v in values {
                        known.insert(super::fix::enum_flag(name, v));
                    }
                }
                Property::Texture { name, .. } => {
                    known.insert(format!("HAS_{}", name.to_ascii_uppercase()));
                }
                _ => {}
            }
        }
        let mut names: Vec<&str> = known.iter().map(String::as_str).collect();
        names.sort_unstable();
        let mut out = Vec::new();
        for &i in live {
            let Some(c) = &self.nodes[i].cond else {
                continue;
            };
            let mut defs = Vec::new();
            c.defs(&mut defs);
            for d in defs {
                if !known.contains(&d) {
                    out.push(
                        self.node_diag(
                            i,
                            code::PROPERTY,
                            format!("`{d}` is not a shader def of this material"),
                        )
                        .help(suggestion(
                            &d,
                            names.iter().copied(),
                            "defs",
                        )),
                    );
                }
            }
        }
        self.diags.extend(out);
    }

    /// The stage a node's own op demands: `Some(true)` fragment only, `Some(false)` vertex only.
    pub(crate) fn stage_of(&self, i: usize) -> Option<(StageReq, &'static str)> {
        match &self.nodes[i].n.op {
            o if o.sample().is_some_and(|(_, level)| !level) => {
                Some((StageReq::Fragment, "`textureSample` is fragment-only"))
            }
            Op::Transform(from, to, _) => {
                if *from == Space::Object || *to == Space::Object {
                    Some((
                        StageReq::Vertex,
                        "object space is the mesh matrix, which only `vertex()` has",
                    ))
                } else if *from == Space::Tangent || *to == Space::Tangent {
                    Some((
                        StageReq::Fragment,
                        "tangent space is built from the fragment's normal and tangent",
                    ))
                } else {
                    None
                }
            }
            Op::Ddx | Op::Ddy | Op::Fwidth => Some((
                StageReq::Fragment,
                "screen-space derivatives are fragment-only",
            )),
            Op::ViewDirection | Op::ScreenPosition => Some((
                StageReq::Fragment,
                "it reads a field of `SurfaceInput`, which `vertex()` does not have",
            )),
            Op::Call(p) => {
                let sig = self.lib.get(p)?;
                match sig.stage {
                    StageReq::Any => None,
                    StageReq::Fragment => Some((StageReq::Fragment, "it samples with derivatives")),
                    StageReq::Vertex => Some((StageReq::Vertex, "it is a vertex function")),
                    StageReq::Compute => Some((
                        StageReq::Compute,
                        "it works on a particle's state in a compute shader",
                    )),
                    StageReq::Light => Some((
                        StageReq::Light,
                        "it shades one light, which only `light()` has",
                    )),
                    StageReq::Ambient => Some((
                        StageReq::Ambient,
                        "it shades the indirect light, which only `ambient()` has",
                    )),
                }
            }
            _ => None,
        }
    }

    pub(crate) fn node_error(&self, i: usize, code: &'static str, msg: String) -> GraphDiagnostic {
        self.node_diag(i, code, msg)
    }
}

/// `Mul` for `Mul`, `Call(bevy_prism::noise::fbm3)` for a call (what a message calls a node).
pub(crate) fn op_title(op: &Op) -> String {
    match op {
        Op::Call(p) => p.rsplit("::").next().unwrap_or(p).to_string(),
        Op::LightInput(f)
        | Op::AmbientInput(f)
        | Op::SurfaceValue(f)
        | Op::SubInput(f)
        | Op::SubOutput(f) => format!("{}(\"{f}\")", op.name()),
        other => other.name().to_string(),
    }
}

fn unknown_call(n: &Node, lib: &NodeLibrary) -> GraphDiagnostic {
    let Op::Call(path) = &n.op else {
        unreachable!("only a Call can lack ports")
    };
    let mut help = String::new();
    if let Some(s) = did_you_mean(path, lib.paths()) {
        help = format!("did you mean `{s}`? ");
    }
    if lib.is_hidden(path) {
        help.push_str("it is hidden from the node library by its module's `.nodes.ron`");
    } else {
        help.push_str(
            "a function is a node when its `///` docs say `@node` (or a `.nodes.ron` lists it) and its module is scanned",
        );
    }
    GraphDiagnostic::error(
        code::NODE,
        format!("`{path}` is not a function of the node library"),
    )
    .on_node(&n.id, n.src)
    .help(help)
}

fn unknown_subgraph(n: &Node, path: &str, store: &GraphStore) -> GraphDiagnostic {
    let (msg, help) = match store.get(path) {
        Some(g) => (
            format!(
                "`{path}` is a `kind: {}` graph, not a subgraph",
                g.kind.name()
            ),
            "a subgraph has `kind: Subgraph(inputs: [..], outputs: [..])`".to_string(),
        ),
        None => {
            let paths: Vec<&str> = store.graphs().map(|(p, _)| p).collect();
            let mut help = String::new();
            if let Some(s) = did_you_mean(path, paths.iter().copied()) {
                help = format!("did you mean `{s}`? ");
            }
            help.push_str("a subgraph is a `.pgraph` path relative to the asset root, read by the loader (a missing file is the usual cause)");
            (format!("the subgraph `{path}` was not found"), help)
        }
    };
    GraphDiagnostic::error(code::SUBGRAPH, msg)
        .on_node(&n.id, n.src)
        .help(help)
}

/// The type of `Swizzle(mask)` over `src`.
fn swizzle_ty(src: Ty, mask: &str) -> Result<Ty, String> {
    let (Some(w), Some(s)) = (src.width(), src.scalar()) else {
        return Err(format!(
            "`Swizzle(\"{mask}\")` needs a vector, but its input is a `{}`",
            show(src)
        ));
    };
    if w < 2 || matches!(src, Ty::Mat(_)) {
        return Err(format!(
            "`Swizzle(\"{mask}\")` needs a vector, but its input is a `{}`",
            show(src)
        ));
    }
    if mask.is_empty() || mask.len() > 4 {
        return Err(format!(
            "`Swizzle(\"{mask}\")`: the mask has 1 to 4 components"
        ));
    }
    let xyzw = mask.chars().all(|c| "xyzw".contains(c));
    let rgba = mask.chars().all(|c| "rgba".contains(c));
    if !xyzw && !rgba {
        return Err(format!("`Swizzle(\"{mask}\")`: not a swizzle mask"));
    }
    let letters = if xyzw { "xyzw" } else { "rgba" };
    for c in mask.chars() {
        let idx = letters.find(c).expect("checked") as u8;
        if idx >= w {
            return Err(format!(
                "`Swizzle(\"{mask}\")` reads component `{c}`, but its input is a `{}`",
                show(src)
            ));
        }
    }
    Ok(if mask.len() == 1 {
        Ty::Scalar(s)
    } else {
        Ty::Vec(mask.len() as u8, s)
    })
}

trait Norm {
    fn norm(self) -> Ty;
}
impl Norm for Ty {
    /// A `Vec(1, s)` is the scalar.
    fn norm(self) -> Ty {
        match self {
            Ty::Vec(1, s) => Ty::Scalar(s),
            t => t,
        }
    }
}
