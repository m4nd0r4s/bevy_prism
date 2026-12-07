//! The GPU dependency graph as a node graph, so the node canvas can draw it (`docs/ux-overhaul-
//! proposal.md` §5.6): one node per [`GraphNodeInfo`](crate::GraphNodeInfo) (a dispatch, a render
//! system, a consumer), one wire per edge, and one **input port per incoming edge**, named after
//! the hazard (`RAW instances`, `WAR instances`, `WAW state`), so the reason of an edge is written
//! on the box it enters.
//!
//! Nothing here edits anything: [`Dag`] is a [`Graph`] and the [`NodeLibrary`] that describes its
//! nodes, and [`GraphEditor::open_read_only`](crate::graph::GraphEditor::open_read_only) keeps it
//! as a session that rejects every command but the selection. The layout is the editor's own
//! Tidy ([`prism_nodes::edit::layout::tidy`]), run once when the graph is built.

use prism_nodes::edit::layout;
use prism_nodes::{
    CallIn, CallOut, CallSig, Graph, GraphStore, Kind, Node, NodeLibrary, NodeMeta, Op, Scalar, Ty,
    Wire,
};

use crate::model::GraphSnapshot;

/// The session path the Dependencies page opens its graph under.
pub const DAG_PATH: &str = "gpu://dependencies";

/// The graph, its library and which node is which.
#[derive(Clone)]
pub struct Dag {
    /// The nodes (ids `n0`, `n1`, ...: the index in the snapshot) and their wires.
    pub graph: Graph,
    /// What describes the nodes: a signature per node, titled with the node's name.
    pub library: NodeLibrary,
    /// The node names, by index.
    pub names: Vec<String>,
}

impl Dag {
    /// The node id of the snapshot node `i`.
    pub fn id_of(i: usize) -> String {
        format!("n{i}")
    }

    /// The snapshot index of node `id`.
    pub fn index_of(id: &str) -> Option<usize> {
        id.strip_prefix('n')?.parse().ok()
    }

    /// The name of node `id`.
    pub fn name_of(&self, id: &str) -> Option<&str> {
        Self::index_of(id)
            .and_then(|i| self.names.get(i))
            .map(String::as_str)
    }

    /// The node id of the node called `name`.
    pub fn id_named(&self, name: &str) -> Option<String> {
        self.names.iter().position(|n| n == name).map(Self::id_of)
    }
}

/// The category the canvas colors a node's header by (`library_category`).
fn category(kind: &str) -> &'static str {
    match kind {
        "dispatch" => "Dispatch",
        "render" => "Render",
        "consumer" => "Consumer",
        _ => "Graph",
    }
}

/// The type of what a node produces: it only picks the wire's color.
fn out_ty(kind: &str) -> Ty {
    match kind {
        "dispatch" => Ty::Scalar(Scalar::F32),
        "render" => Ty::Vec(3, Scalar::F32),
        _ => Ty::Scalar(Scalar::U32),
    }
}

/// Builds the graph of `snapshot`. `details[i]` is the line the node's tooltip shows (its stage,
/// its time); a missing one is empty.
pub fn build(snapshot: &GraphSnapshot, details: &[String]) -> Dag {
    let mut graph = Graph::new("gpu dependencies", Kind::Surface);
    let mut library = NodeLibrary::empty();
    let mut ports: Vec<Vec<(String, usize)>> = vec![Vec::new(); snapshot.nodes.len()];
    for (from, to, why) in &snapshot.edges {
        if *from >= snapshot.nodes.len() || *to >= snapshot.nodes.len() {
            continue;
        }
        // One port per edge, named after the hazard; two edges with the same reason get a number.
        let mut name = why.clone();
        let mut n = 1;
        while ports[*to].iter().any(|(p, _)| *p == name) {
            n += 1;
            name = format!("{why} {n}");
        }
        ports[*to].push((name, *from));
    }
    for (i, n) in snapshot.nodes.iter().enumerate() {
        let path = format!("gpu::{}::{i}", n.kind);
        let mut sig = CallSig::new(
            &path,
            ports[i]
                .iter()
                .map(|(p, _)| CallIn::new(p, Ty::Scalar(Scalar::F32), None))
                .collect(),
            vec![CallOut {
                name: "out".into(),
                ty: out_ty(&n.kind),
                member: None,
            }],
        );
        // An input takes whatever the edge's source produces: its type is the source's.
        for (inp, (_, from)) in sig.inputs.iter_mut().zip(&ports[i]) {
            inp.ty = out_ty(&snapshot.nodes[*from].kind);
        }
        sig.meta = NodeMeta {
            title: format!("{}{}", n.name, if n.inferred { " *" } else { "" }),
            category: category(&n.kind).into(),
            description: details.get(i).cloned().unwrap_or_default(),
            ..NodeMeta::default()
        };
        library.insert(sig);
        let mut node = Node::new(&Dag::id_of(i), Op::Call(path));
        for (p, from) in &ports[i] {
            node = node.with(p, Wire::port(&Dag::id_of(*from), "out"));
        }
        // A first place, by the plan's rank: the columns Tidy lays out follow the wires.
        node.at = (n.rank as f32 * 8.0, n.batch as f32 * 8.0);
        graph.nodes.push(node);
    }
    let moves = {
        let store = GraphStore::default();
        let size = |n: &Node| layout::estimate_size(&graph, n, &library, &store, false);
        layout::tidy(&graph, None, &size, &layout::TidyOptions::default())
    };
    layout::apply(&mut graph, &moves);
    Dag {
        graph,
        library,
        names: snapshot.nodes.iter().map(|n| n.name.clone()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GraphNodeInfo;
    use prism_compute::GpuStage;

    fn node(name: &str, kind: &str, rank: u32) -> GraphNodeInfo {
        GraphNodeInfo {
            name: name.into(),
            kind: kind.into(),
            stage: GpuStage::FrameStart,
            rank,
            batch: 0,
            inferred: false,
        }
    }

    #[test]
    fn one_node_per_node_and_one_port_per_edge() {
        let snap = GraphSnapshot {
            nodes: vec![
                node("cull", "dispatch", 0),
                node("draw", "render", 1),
                node("grass", "consumer", 2),
            ],
            edges: vec![
                (0, 1, "RAW instances".into()),
                (0, 2, "RAW instances".into()),
                (1, 2, "WAR depth".into()),
                (0, 2, "RAW instances".into()),
            ],
            diagnostics: Vec::new(),
        };
        let dag = build(&snap, &[]);
        assert_eq!(dag.graph.nodes.len(), 3);
        assert_eq!(dag.names, ["cull", "draw", "grass"]);
        let grass = dag.graph.node("n2").unwrap();
        let names: Vec<&str> = grass.inputs.0.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["RAW instances", "WAR depth", "RAW instances 2"]);
        assert_eq!(dag.id_named("draw").as_deref(), Some("n1"));
        assert_eq!(dag.name_of("n2"), Some("grass"));
        // Tidy put the producer left of its readers.
        let x = |id: &str| dag.graph.node(id).unwrap().at.0;
        assert!(x("n0") < x("n1") && x("n1") < x("n2"));
    }
}
