//! Copy and paste of a piece of a graph (session G6, proposal §4.1, question 11): a **fragment**
//! is a `.pgraph` text that holds only the copied nodes, the wires between them (a wire to a node
//! that was not copied is dropped), their constants, the groups that lie inside the selection and
//! the properties the nodes read. Because it is a graph, the same reader validates it, and it
//! pastes into another graph, another Prism process or a review comment.
//!
//! Outputs (`SurfaceOutput`, `SubOutput`, ..) are never copied: a graph has one of each. Pasting
//! remaps every id to one that is free in the target graph, moves the fragment so that its top
//! left corner lands at the paste position, and adds the properties the target lacks (a property of
//! the same name that already exists is kept, whatever its type: the compile reports a mismatch on
//! the node).

use std::collections::{BTreeMap, BTreeSet};

use crate::edit::fresh_id;
use crate::model::*;
use crate::read::parse;
use crate::write::write;

/// The most nodes a fragment may hold (a guard against pasting a huge text).
pub const MAX_NODES: usize = 2000;

/// The fragment of `graph` that holds the nodes `ids` (see the [module](self)), as text. `None`
/// when nothing is copyable (an empty selection, or only outputs).
pub fn copy_fragment(graph: &Graph, ids: &BTreeSet<String>) -> Option<String> {
    let mut frag = Graph::new("clipboard", Kind::Surface);
    for n in &graph.nodes {
        if ids.contains(&n.id) && !n.op.is_output() {
            frag.nodes.push(n.clone());
        }
    }
    if frag.nodes.is_empty() {
        return None;
    }
    let have: BTreeSet<String> = frag.nodes.iter().map(|n| n.id.clone()).collect();
    for n in &mut frag.nodes {
        n.inputs
            .0
            .retain(|p| !matches!(&p.wire, Wire::From(src, _) if !have.contains(src)));
    }
    for g in &graph.groups {
        let inside: Vec<String> = g
            .nodes
            .iter()
            .filter(|n| have.contains(*n))
            .cloned()
            .collect();
        if inside.len() >= 2 {
            frag.groups.push(Group {
                title: g.title.clone(),
                nodes: inside,
                color: g.color.clone(),
            });
        }
    }
    // The properties the nodes read, in the order the graph declares them.
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    for n in &frag.nodes {
        match &n.op {
            Op::Property(p) | Op::StaticSwitchEnum(p) => {
                wanted.insert(p.clone());
            }
            Op::StaticSwitch(cond) => {
                for p in &graph.properties {
                    if matches!(p, Property::Variant { .. })
                        && cond
                            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                            .any(|t| t == crate::shader_def_name(p.name()))
                    {
                        wanted.insert(p.name().to_string());
                    }
                }
            }
            _ => {}
        }
    }
    frag.properties = graph
        .properties
        .iter()
        .filter(|p| wanted.contains(p.name()))
        .cloned()
        .collect();
    Some(write(&frag))
}

/// Reads and validates a fragment: the text must be a graph (the reader's errors name the line),
/// with no more than [`MAX_NODES`] nodes and no output node.
pub fn read_fragment(text: &str) -> Result<Graph, String> {
    let t = text.trim();
    if !t.starts_with("Graph(") {
        return Err(
            "the clipboard does not hold a graph fragment (it should start with `Graph(`)".into(),
        );
    }
    let g = parse(t).map_err(|e| e.diagnostic("clipboard", t).to_string())?;
    if g.nodes.is_empty() {
        return Err("the fragment has no nodes".into());
    }
    if g.nodes.len() > MAX_NODES {
        return Err(format!(
            "the fragment has {} nodes (at most {MAX_NODES})",
            g.nodes.len()
        ));
    }
    if let Some(n) = g.nodes.iter().find(|n| n.op.is_output()) {
        return Err(format!(
            "the fragment has the output node `{}` (outputs are not pasted)",
            n.id
        ));
    }
    Ok(g)
}

/// What a paste added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pasted {
    /// The ids the nodes got in the target graph, in the fragment's order.
    pub ids: Vec<String>,
    /// The properties that were added because the target lacked them.
    pub properties: Vec<String>,
}

/// Pastes `frag` into `graph` with its top left corner at `at` (ids remapped, wires between the
/// pasted nodes rewritten, missing properties added).
pub fn paste_fragment(graph: &mut Graph, frag: &Graph, at: (f32, f32)) -> Pasted {
    let min = frag.nodes.iter().fold((f32::MAX, f32::MAX), |m, n| {
        (m.0.min(n.at.0), m.1.min(n.at.1))
    });
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Pasted::default();
    for n in &frag.nodes {
        let id = fresh_id(graph, &n.id);
        map.insert(n.id.clone(), id.clone());
        let mut copy = n.clone();
        copy.id = id.clone();
        copy.at = (n.at.0 - min.0 + at.0, n.at.1 - min.1 + at.1);
        copy.src = Src::default();
        graph.nodes.push(copy);
        out.ids.push(id);
    }
    // Rewrite the wires of the pasted nodes through the map (after all ids are known: a node may
    // read one that comes later in the fragment).
    for id in &out.ids {
        if let Some(n) = graph.nodes.iter_mut().find(|n| &n.id == id) {
            for p in &mut n.inputs.0 {
                p.src = Src::default();
                if let Wire::From(src, _) = &mut p.wire
                    && let Some(new) = map.get(src)
                {
                    *src = new.clone();
                }
            }
        }
    }
    for g in &frag.groups {
        let nodes: Vec<String> = g.nodes.iter().filter_map(|n| map.get(n).cloned()).collect();
        if nodes.len() >= 2 {
            graph.groups.push(Group {
                title: g.title.clone(),
                nodes,
                color: g.color.clone(),
            });
        }
    }
    for p in &frag.properties {
        if graph.property(p.name()).is_none() {
            let mut p = p.clone();
            reset_src(&mut p);
            out.properties.push(p.name().to_string());
            graph.properties.push(p);
        }
    }
    out
}

fn reset_src(p: &mut Property) {
    match p {
        Property::Param { src, .. }
        | Property::Texture { src, .. }
        | Property::Variant { src, .. }
        | Property::Instance { src, .. }
        | Property::Global { src, .. }
        | Property::Curve { src, .. }
        | Property::Gradient { src, .. } => *src = Src::default(),
    }
}
