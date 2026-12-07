//! The editor's fixes of the errors a compile reports, as functions of the graph (G6 adds the UI).
//!
//! [`route_through_custom`] is the one for the `graph::stage` error of a value that `light()` and
//! `ambient()` cannot have (a `SurfaceInput` field, a derivative, a texture sampled with
//! derivatives, a `Varying`): proposal §3.5, "route it through `SurfaceOutput.custom` and read
//! `SurfaceValue("custom")`, the same way a vertex value must go through a `Varying`".

use std::collections::{BTreeMap, BTreeSet};

use super::ir::Ir;
use crate::library::NodeLibrary;
use crate::model::*;
use crate::store::GraphStore;
use crate::ty::Ty;

/// Why a fix cannot be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixError {
    /// The graph has no node with that id.
    NoNode(String),
    /// The node has an error of its own (or none of its inputs type): fix that first.
    Untyped(String),
    /// The graph has no `LightOutput` or `AmbientOutput` of its own: its light chains are in a
    /// shared light graph, and the surface chain belongs to the materials that use it.
    NoLightChain,
    /// The graph has no `SurfaceOutput` to carry the value.
    NoSurfaceOutput,
    /// `SurfaceOutput.custom` already carries something.
    CustomInUse,
    /// The node's value has more than four components or is not a float (`custom` is a `vec4`).
    Type(String),
    /// The light chain reads several outputs of the node: route one at a time.
    SeveralOutputs(String),
    /// A node that reads the value is also read by the surface chain: duplicate it first.
    Shared(String),
}

impl std::fmt::Display for FixError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FixError::NoNode(n) => write!(f, "the graph has no node `{n}`"),
            FixError::Untyped(n) => write!(f, "the node `{n}` has an error of its own: fix it first"),
            FixError::NoLightChain => f.write_str("the graph has no `LightOutput` or `AmbientOutput` of its own (its light is a shared light graph: open a material that uses it)"),
            FixError::NoSurfaceOutput => f.write_str("the graph has no `SurfaceOutput` to carry the value"),
            FixError::CustomInUse => f.write_str("`SurfaceOutput.custom` already carries a value: pack both into the `vec4`, or route one of them by hand"),
            FixError::Type(t) => write!(f, "`custom` is a `vec4<f32>`: a value of type `{t}` does not fit"),
            FixError::SeveralOutputs(n) => write!(f, "the light chain reads several outputs of `{n}`: route one at a time"),
            FixError::Shared(n) => write!(f, "the node `{n}` is read by both chains: duplicate it, then route the copy"),
        }
    }
}

impl std::error::Error for FixError {}

/// The type of every output of every node, by node id: `(output port, type)`.
pub type NodeTypes = BTreeMap<String, Vec<(String, Ty)>>;

/// The types of every output of every node of `graph`, as the type pass finds them, by node id
/// and output port. A node that has an error (or reads one) has no entry. Nodes no output reads
/// are typed too, which a compile skips.
pub fn node_types(graph: &Graph, library: &NodeLibrary, store: &GraphStore) -> NodeTypes {
    type_check(graph, library, store).0
}

/// [`node_types`] and the diagnostics the type pass finds on **every** node, including the ones
/// no output reads (a compile skips those): the editor shows a wire that does not type as soon as
/// it is made, before the node is connected to anything.
pub fn type_check(
    graph: &Graph,
    library: &NodeLibrary,
    store: &GraphStore,
) -> (NodeTypes, Vec<crate::diag::GraphDiagnostic>) {
    // An enum switch is typed as the nested static switches it compiles to (the first one keeps
    // the node's id), so the editor sees its type too (prism-c9z.49).
    let desugared = desugar_enum_switches(graph).ok().flatten();
    let graph = desugared.as_ref().unwrap_or(graph);
    let mut ir = Ir::new(graph, library, store);
    let all: Vec<usize> = (0..ir.nodes.len()).collect();
    let order = ir.post_order(&all, true);
    ir.types(&order);
    let types = ir
        .nodes
        .iter()
        .filter(|n| n.ok && !n.outs.is_empty())
        .map(|n| {
            (
                n.n.id.clone(),
                n.outs.iter().map(|o| (o.name.clone(), o.ty)).collect(),
            )
        })
        .collect();
    (types, ir.diags)
}

/// The type of what `wire` carries, from the types of the graph (`None` when it is not known).
fn wire_type(wire: &Wire, types: &NodeTypes) -> Option<Ty> {
    match wire {
        Wire::Const(l) => Some(l.ty()),
        Wire::From(src, port) => {
            let outs = types.get(src)?;
            match port {
                Some(p) => outs.iter().find(|(n, _)| n == p).map(|(_, t)| *t),
                None => outs.first().map(|(_, t)| *t),
            }
        }
    }
}

/// What a muted node passes through for its output `ty`: the wire of its first input whose type
/// converts to `ty` (Blender's rule, proposal §4.2). `None` when no wired input does.
fn pass_through(
    graph: &Graph,
    node: &Node,
    ty: Option<Ty>,
    types: &NodeTypes,
    library: &NodeLibrary,
    store: &GraphStore,
) -> Option<Wire> {
    let ports = crate::edit::input_ports(graph, node, library, store);
    for p in &ports {
        let Some(w) = node.inputs.get(&p.name).map(|x| &x.wire) else {
            continue;
        };
        let (Some(from), Some(to)) = (wire_type(w, types), ty) else {
            // A type nobody knows: the first wired input is the best guess.
            return Some(w.clone());
        };
        if crate::ty::convert(from, to).is_ok() {
            return Some(w.clone());
        }
    }
    None
}

/// The graph with every muted node bypassed (`Node::mute`, proposal M1): each consumer of a muted
/// node reads what the node would have passed through (its first input that converts to the
/// output's type, or a zero when none does), and the node itself becomes a `Reroute` of its first
/// output's pass-through (it keeps its id, so a diagnostic or a preview that names it still finds
/// it). Output nodes are never muted. `None` if the graph has no muted node.
pub(crate) fn bypass_muted(
    graph: &Graph,
    library: &NodeLibrary,
    store: &GraphStore,
) -> Option<Graph> {
    let muted: Vec<usize> = graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.mute && !n.op.is_output())
        .map(|(i, _)| i)
        .collect();
    if muted.is_empty() {
        return None;
    }
    let types = node_types(graph, library, store);
    let mut out = graph.clone();
    for &i in &muted {
        let node = &graph.nodes[i];
        let outs: Vec<(String, Option<Ty>)> = match types.get(&node.id) {
            Some(o) if !o.is_empty() => o.iter().map(|(n, t)| (n.clone(), Some(*t))).collect(),
            _ => vec![("out".to_string(), None)],
        };
        let zero = |ty: Option<Ty>| Wire::Const(crate::edit::default_lit(ty.unwrap_or(Ty::F32)));
        let chosen: Vec<Wire> = outs
            .iter()
            .map(|(_, t)| {
                pass_through(graph, node, *t, &types, library, store).unwrap_or_else(|| zero(*t))
            })
            .collect();
        // Consumers read the pass-through of the output they named (the first one by default).
        for n in &mut out.nodes {
            if n.id == node.id {
                continue;
            }
            for p in &mut n.inputs.0 {
                let Wire::From(src, port) = &p.wire else {
                    continue;
                };
                if src != &node.id {
                    continue;
                }
                let k = match port {
                    Some(name) => outs.iter().position(|(o, _)| o == name),
                    None => Some(0),
                };
                if let Some(k) = k {
                    p.wire = chosen[k].clone();
                }
            }
        }
        if let Some(m) = out.nodes.iter_mut().find(|n| n.id == node.id) {
            m.op = Op::Reroute;
            m.inputs = Ports::default();
            m.inputs.set("v", chosen[0].clone());
            m.mute = false;
        }
    }
    Some(out)
}

/// Can `node` be muted? A node can when something passes through it: a `Const` (it becomes a
/// zero) or a node with an input whose type converts to its output's (Blender's rule, §4.2).
/// `Err` carries the reason (`no input passes through`); an output node cannot be muted.
pub fn can_mute(
    graph: &Graph,
    node: &str,
    library: &NodeLibrary,
    store: &GraphStore,
) -> Result<(), String> {
    use crate::edit::Accepts;
    let Some(n) = graph.node(node) else {
        return Err(format!("the graph has no node `{node}`"));
    };
    if n.op.is_output() {
        return Err("an output node cannot be muted".into());
    }
    if matches!(n.op, Op::Const(_) | Op::Reroute) {
        return Ok(());
    }
    let types = node_types(graph, library, store);
    let out_ty = types
        .get(node)
        .and_then(|o| o.first())
        .map(|(_, t)| *t)
        .or_else(
            || match crate::edit::output_ports(graph, n, library, store, &types).first() {
                Some(o) => o.ty,
                None => None,
            },
        );
    let ports = crate::edit::input_ports(graph, n, library, store);
    let ok = ports.iter().any(|p| match (p.accepts, out_ty) {
        (_, None) | (Accepts::Any, _) => true,
        (Accepts::Number, Some(t)) => {
            t.width().is_some()
                && matches!(
                    t.scalar(),
                    Some(crate::ty::Scalar::F32 | crate::ty::Scalar::I32 | crate::ty::Scalar::U32)
                )
        }
        (Accepts::Fixed(f), Some(t)) => crate::ty::convert(f, t).is_ok(),
    });
    if ok {
        Ok(())
    } else {
        Err("no input passes through".into())
    }
}

/// The store with the muted nodes of its graphs bypassed (a subgraph or a light graph can have
/// muted nodes too), or `None` if none has any.
pub(crate) fn bypass_store(store: &GraphStore, library: &NodeLibrary) -> Option<GraphStore> {
    if !store
        .graphs()
        .any(|(_, g)| g.nodes.iter().any(|n| n.mute && !n.op.is_output()))
    {
        return None;
    }
    let mut out = store.clone();
    for (path, g) in store.graphs() {
        if let Some(b) = bypass_muted(g, library, store) {
            out.insert(path, b);
        }
    }
    Some(out)
}

fn fresh_id(g: &Graph, base: &str) -> String {
    let mut id = base.to_string();
    let mut k = 2;
    while g.node(&id).is_some() {
        id = format!("{base}_{k}");
        k += 1;
    }
    id
}

/// Routes the value of `node` into the light chains through `SurfaceOutput.custom`: the value is
/// padded to a `vec4` (`Append` of zeros) into `custom`, read back with `SurfaceValue("custom")`
/// and cut to its width (`Swizzle`), and every node of the light chains that read `node` reads
/// that instead. The surface chain keeps reading `node` itself.
///
/// This is the fix for a `graph::stage` error of a node the light chains cannot have. `node` is
/// the producer the error names (`Input("uv")`, a derivative, a `Varying`): it stays in the
/// surface chain, so its own inputs must be surface values. A graph with an error in the node
/// itself (its inputs do not type) is [`FixError::Untyped`].
pub fn route_through_custom(
    graph: &Graph,
    library: &NodeLibrary,
    store: &GraphStore,
    node: &str,
) -> Result<Graph, FixError> {
    // An enum switch is typed as the nested static switches it compiles to (the first one keeps
    // the node's id), so the editor sees its type too (prism-c9z.49).
    let desugared = desugar_enum_switches(graph).ok().flatten();
    let graph = desugared.as_ref().unwrap_or(graph);
    let mut ir = Ir::new(graph, library, store);
    let all: Vec<usize> = (0..ir.nodes.len()).collect();
    let order = ir.post_order(&all, true);
    ir.types(&order);
    let Some(&x) = ir.index.get(node) else {
        return Err(FixError::NoNode(node.to_string()));
    };
    if !ir.nodes[x].ok || ir.nodes[x].outs.is_empty() {
        return Err(FixError::Untyped(node.to_string()));
    }
    let light_roots: Vec<usize> = (0..ir.nodes.len())
        .filter(|&i| matches!(ir.nodes[i].n.op, Op::LightOutput | Op::AmbientOutput))
        .collect();
    if light_roots.is_empty() {
        return Err(FixError::NoLightChain);
    }
    let Some(so) = ir.find_op(|o| matches!(o, Op::SurfaceOutput)) else {
        return Err(FixError::NoSurfaceOutput);
    };
    if graph.nodes[so].inputs.get("custom").is_some() {
        return Err(FixError::CustomInUse);
    }
    let light_nodes: BTreeSet<usize> = ir.post_order(&light_roots, false).into_iter().collect();
    let mut surface_roots = vec![so];
    surface_roots.extend(ir.find_op(|o| matches!(o, Op::VertexOutput)));
    let surface_nodes: BTreeSet<usize> = ir.post_order(&surface_roots, true).into_iter().collect();

    // The consumers in the light chains, and the output they read.
    let mut consumers: Vec<usize> = Vec::new();
    let mut read: BTreeSet<Option<String>> = BTreeSet::new();
    for &c in &light_nodes {
        for p in &ir.nodes[c].n.inputs.0 {
            if let Wire::From(src, port) = &p.wire
                && src == node
            {
                if !consumers.contains(&c) {
                    consumers.push(c);
                }
                read.insert(port.clone());
            }
        }
    }
    if consumers.is_empty() {
        return Err(FixError::NoLightChain);
    }
    for &c in &consumers {
        if surface_nodes.contains(&c) {
            return Err(FixError::Shared(ir.nodes[c].n.id.clone()));
        }
    }
    if read.len() > 1 {
        return Err(FixError::SeveralOutputs(node.to_string()));
    }
    let port = read.into_iter().next().flatten();
    let outs = &ir.nodes[x].outs;
    let out = match &port {
        Some(p) => outs.iter().find(|o| &o.name == p),
        None => ir.nodes[x].default_out.and_then(|d| outs.get(d)),
    }
    .ok_or_else(|| FixError::Untyped(node.to_string()))?;
    let width = match out.ty {
        Ty::Scalar(crate::ty::Scalar::F32) => 1u8,
        Ty::Vec(n @ 2..=4, crate::ty::Scalar::F32) => n,
        Ty::Color => 4,
        other => return Err(FixError::Type(other.wgsl())),
    };

    let mut g = graph.clone();
    let at = graph.nodes[x].at;
    let mut prev = Wire::From(node.to_string(), port);
    // Pad to a `vec4<f32>` with zeros: `Append` adds one component at a time.
    for k in width..4 {
        let id = fresh_id(&g, &format!("{node}_pad"));
        g.nodes.push(
            Node::new(&id, Op::Append)
                .with("a", prev)
                .with("b", Wire::Const(crate::Lit::F32(0.0)))
                .at(at.0 + 160.0 * f32::from(k - width + 1), at.1 + 120.0),
        );
        prev = Wire::from(&id);
    }
    if let Some(n) = g.nodes.iter_mut().find(|n| n.id == graph.nodes[so].id) {
        n.inputs.set("custom", prev);
    }
    let read_id = fresh_id(&g, &format!("{node}_custom"));
    g.nodes
        .push(Node::new(&read_id, Op::SurfaceValue("custom".into())).at(at.0, at.1 + 240.0));
    let value = match width {
        4 => Wire::from(&read_id),
        w => {
            let id = fresh_id(&g, &format!("{node}_unpack"));
            g.nodes.push(
                Node::new(&id, Op::Swizzle("xyzw"[..w as usize].into()))
                    .with("v", Wire::from(&read_id))
                    .at(at.0 + 160.0, at.1 + 240.0),
            );
            Wire::from(&id)
        }
    };
    // The light chain reads the routed value.
    let consumer_ids: BTreeSet<String> = consumers
        .iter()
        .map(|&c| ir.nodes[c].n.id.clone())
        .collect();
    for n in &mut g.nodes {
        if !consumer_ids.contains(&n.id) {
            continue;
        }
        for p in &mut n.inputs.0 {
            if matches!(&p.wire, Wire::From(src, _) if src == node) {
                p.wire = value.clone();
            }
        }
    }
    Ok(g)
}

// ---------------------------------------------------------------------------
// `StaticSwitchEnum`
// ---------------------------------------------------------------------------

/// `Low` → `LOW`, `HighQuality` → `HIGH_QUALITY`: the suffix of the flag a `GpuType` enum's
/// `ShaderDefSource` defines for a variant (`QUALITY_HIGH_QUALITY`); the same function as
/// `prism_shader::shader_def_name`.
pub fn shader_def_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            out.push('_');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c.to_ascii_uppercase());
    }
    out
}

/// The flag `<NAME>_<VARIANT>` of a variant of the enum property `name`.
pub fn enum_flag(name: &str, variant: &str) -> String {
    format!("{}_{}", name.to_ascii_uppercase(), shader_def_name(variant))
}

/// Replaces each `StaticSwitchEnum("quality")` by nested `StaticSwitch`es over the flags of the
/// enum property's variants: the first variant's switch keeps the node's id (so every wire that
/// read the node still does) and its `off` branch is the next variant's switch; the last variant
/// is the `else`, because exactly one flag is true. `Ok(None)` if the graph has none.
pub(crate) fn desugar_enum_switches(
    g: &Graph,
) -> Result<Option<Graph>, Vec<crate::diag::GraphDiagnostic>> {
    use crate::diag::{GraphDiagnostic, code};
    if !g
        .nodes
        .iter()
        .any(|n| matches!(n.op, Op::StaticSwitchEnum(_)))
    {
        return Ok(None);
    }
    let mut out = g.clone();
    out.nodes.clear();
    let mut diags: Vec<GraphDiagnostic> = Vec::new();
    for n in &g.nodes {
        let Op::StaticSwitchEnum(prop) = &n.op else {
            out.nodes.push(n.clone());
            continue;
        };
        let values = match g.property(prop) {
            Some(Property::Variant { values, .. }) if !values.is_empty() => values.clone(),
            Some(Property::Variant { .. }) => {
                diags.push(
                    GraphDiagnostic::error(
                        code::PROPERTY,
                        format!("`{prop}` is not an enum variant (it has no `values`)"),
                    )
                    .on_node(&n.id, n.src)
                    .help(format!(
                        "use `StaticSwitch(\"{}\")` for a `Bool`, or give the variant `values: [..]`",
                        prop.to_ascii_uppercase()
                    )),
                );
                continue;
            }
            _ => {
                diags.push(
                    GraphDiagnostic::error(
                        code::PROPERTY,
                        format!("the graph declares no enum variant `{prop}`"),
                    )
                    .on_node(&n.id, n.src)
                    .help("declare it: `Variant(name: \"quality\", values: [\"Low\", \"High\"], default: Low)`"),
                );
                continue;
            }
        };
        for p in &n.inputs.0 {
            if !values.contains(&p.name) {
                diags.push(
                    GraphDiagnostic::error(
                        code::INPUT,
                        format!("`StaticSwitchEnum(\"{prop}\")` has no input `{}`", p.name),
                    )
                    .on_node(&n.id, n.src)
                    .help(format!(
                        "its inputs are the variants: {}",
                        values.join(", ")
                    )),
                );
            }
        }
        let mut wires: Vec<Option<Wire>> = Vec::new();
        for v in &values {
            let w = n.inputs.get(v).map(|p| p.wire.clone());
            if w.is_none() {
                diags.push(
                    GraphDiagnostic::error(
                        code::INPUT,
                        format!("`StaticSwitchEnum(\"{prop}\")`: the input `{v}` is not connected"),
                    )
                    .on_node(&n.id, n.src)
                    .help("every variant needs a value: the shader is built for each of them"),
                );
            }
            w.map(|w| wires.push(Some(w))).unwrap_or(());
        }
        if wires.len() != values.len() {
            continue;
        }
        let wires: Vec<Wire> = wires.into_iter().flatten().collect();
        let mut ids: Vec<String> = vec![n.id.clone()];
        for k in 1..values.len().saturating_sub(1) {
            let mut id = format!("{}.{k}", n.id);
            while g.node(&id).is_some() || ids.contains(&id) {
                id.push('_');
            }
            ids.push(id);
        }
        if values.len() == 1 {
            let mut r = Node::new(&n.id, Op::Reroute);
            r.label = n.label.clone();
            r.at = n.at;
            r.src = n.src;
            r.inputs.set("v", wires[0].clone());
            out.nodes.push(r);
            continue;
        }
        for k in 0..values.len() - 1 {
            let mut s = Node::new(&ids[k], Op::StaticSwitch(enum_flag(prop, &values[k])));
            s.label = if k == 0 { n.label.clone() } else { None };
            s.at = n.at;
            s.src = n.src;
            s.inputs.set("on", wires[k].clone());
            let off = if k + 2 == values.len() {
                wires[k + 1].clone()
            } else {
                Wire::From(ids[k + 1].clone(), None)
            };
            s.inputs.set("off", off);
            out.nodes.push(s);
        }
    }
    if diags.is_empty() {
        Ok(Some(out))
    } else {
        Err(diags)
    }
}
