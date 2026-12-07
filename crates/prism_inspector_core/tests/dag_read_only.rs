//! The GPU dependency graph as a read-only session of the graph editor (U9): it opens, the
//! selection moves, and every command that would edit it is rejected.
//!
//!   cargo test -p prism_inspector_core --test dag_read_only

use prism_compute::GpuStage;
use prism_inspector_core::dag::{DAG_PATH, build};
use prism_inspector_core::graph::{EditEnv, GraphEditor, NodesPanelCommand, Outcome};
use prism_inspector_core::{GraphNodeInfo, GraphSnapshot};

fn snapshot() -> GraphSnapshot {
    let node = |name: &str, kind: &str, rank| GraphNodeInfo {
        name: name.into(),
        kind: kind.into(),
        stage: GpuStage::BeforePrepass,
        rank,
        batch: 0,
        inferred: false,
    };
    GraphSnapshot {
        nodes: vec![node("seed", "dispatch", 0), node("cull", "dispatch", 1)],
        edges: vec![(0, 1, "RAW all".into())],
        diagnostics: Vec::new(),
    }
}

#[test]
fn a_read_only_graph_takes_the_selection_and_nothing_else() {
    let dag = build(&snapshot(), &[]);
    let before = dag.graph.clone();
    let env = EditEnv {
        library: std::sync::Arc::new(dag.library.clone()),
        ..Default::default()
    };
    let mut editor = GraphEditor::default();
    editor.open_read_only(DAG_PATH, dag.graph.clone());
    assert!(editor.current().unwrap().read_only);
    // Selecting works.
    let out = editor.apply(
        NodesPanelCommand::Select {
            nodes: vec!["n1".into()],
            extend: false,
        },
        &env,
    );
    assert_eq!(out, Outcome::Done);
    assert!(editor.current().unwrap().selection.nodes.contains("n1"));
    // Everything that edits is rejected, and the graph is what it was.
    for cmd in [
        NodesPanelCommand::Move {
            nodes: vec![("n0".into(), (500.0, 500.0))],
            is_final: true,
        },
        NodesPanelCommand::Delete {
            nodes: vec!["n0".into()],
            wires: Vec::new(),
        },
        NodesPanelCommand::Tidy {
            selection_only: false,
            sizes: Vec::new(),
        },
        NodesPanelCommand::AddNode {
            key: "op:Add".into(),
            at: (0.0, 0.0),
            from: None,
        },
    ] {
        let out = editor.apply(cmd.clone(), &env);
        assert!(
            matches!(out, Outcome::Rejected(_)),
            "{cmd:?} was not rejected: {out:?}"
        );
    }
    let s = editor.current().unwrap();
    assert_eq!(s.graph, before);
    assert_eq!(s.depth(), (0, 0));
    assert!(!s.dirty() || s.has_file);
}
