//! The Dependencies page (U9, prism-az1.11): the GPU graph drawn with the node canvas in read-only
//! mode. A test builds the grass graph, asserts its nodes and its edges on the canvas, and checks
//! that nothing edits it: the model rejects the commands and a real pointer drag moves nothing.
//!
//!   cargo test -p prism_inspector --test dependencies_panel

mod common;

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_bevy_compat::render::ShaderBuffer;
use prism_compute::{GpuStage, JobSchedule, JobStatus};
use prism_graph::{GpuNode, GraphSettings, NodeKind, PrismGraph};
use prism_inspector::panels::graph::DependenciesUi;
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::widgets::NodeCanvas;
use prism_inspector::widgets::node_canvas::ReadOnlyGraph;
use prism_inspector::{InspectorUi, Panel};
use prism_inspector_core::dag::Dag;
use prism_inspector_core::graph::{EditEnv, NodesPanelCommand, Outcome};
use prism_inspector_core::{GraphEditor, InspectorModel};

fn buf(n: u128) -> AssetId<ShaderBuffer> {
    AssetId::Uuid {
        uuid: Uuid::from_u128(n),
    }
}

/// The frame of `grass`: seed (once), reset the counters, cull, audit, and the material that
/// reads the visible blades.
fn grass_graph() -> PrismGraph {
    let (all, counts, stats, visible) = (buf(1), buf(2), buf(3), buf(4));
    let nodes = vec![
        GpuNode::new("seed_grass", NodeKind::Dispatch)
            .stage(GpuStage::FrameStart)
            .writes(all)
            .seq(0),
        GpuNode::new("cull_reset", NodeKind::Dispatch)
            .stage(GpuStage::FrameStart)
            .writes(counts)
            .writes(stats)
            .seq(1),
        GpuNode::new("cull_grass", NodeKind::Dispatch)
            .stage(GpuStage::BeforePrepass)
            .reads(all)
            .read_writes(counts)
            .read_writes(stats)
            .writes(visible)
            .seq(2),
        GpuNode::new("audit_grass", NodeKind::Dispatch)
            .stage(GpuStage::BeforePrepass)
            .reads(visible)
            .reads(counts)
            .reads(stats)
            .seq(3),
        GpuNode::new("material:grass#0", NodeKind::Consumer)
            .stage(GpuStage::AfterMainPass)
            .reads(visible)
            .seq(4),
    ];
    PrismGraph::build(nodes, &GraphSettings::default())
}

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, Vec2::new(1200.0, 940.0), 1.0)?;
    // The compute plugin keeps the graph it has while the frame's input does not change.
    ui.wait_frames(3);
    ui.world_mut().insert_resource(grass_graph());
    open_on(&mut ui, Panel::Graph);
    ui.wait_until("the canvas has the nodes", 120, |w| {
        let mut q = w.query::<&NodeCanvas>();
        q.iter(w).any(|c| c.read_only && c.boxes.len() == 5)
    });
    ui.wait_frames(8);
    Some(ui)
}

#[test]
fn the_grass_graph_is_drawn_read_only_with_its_nodes_and_edges() {
    let Some(mut ui) = rig("deps_grass") else {
        return;
    };
    let model = ui.world().resource::<InspectorModel>().graph.clone();
    assert_eq!(model.nodes.len(), 5);
    assert!(model.edges.len() >= 4, "{:?}", model.edges);
    let w = ui.world_mut();
    let mut q = w.query::<&NodeCanvas>();
    let c = q.iter(w).find(|c| c.read_only).expect("the canvas");
    // One box per node, named as the graph names it.
    assert_eq!(c.boxes.len(), model.nodes.len());
    let state = w.resource::<DependenciesUi>();
    let dag_ids: Vec<&String> = state.ids.iter().collect();
    assert_eq!(dag_ids.len(), 5);
    for id in &state.ids {
        assert!(c.node_box(id).is_some(), "a box for {id}");
    }
    // One wire per edge; each joins the boxes of its two nodes.
    assert_eq!(c.wire_list.len(), model.edges.len());
    for (from, to, _) in &model.edges {
        assert!(
            c.wire_list
                .iter()
                .any(|w| w.from.node == Dag::id_of(*from) && w.to.node == Dag::id_of(*to)),
            "an edge {from} -> {to}"
        );
    }
    // The inputs carry the hazard that makes the edge.
    let cull = model
        .nodes
        .iter()
        .position(|n| n.name == "cull_grass")
        .unwrap();
    let b = c.node_box(&Dag::id_of(cull)).unwrap();
    assert!(
        b.inputs.iter().any(|p| p.name.starts_with("RAW")),
        "{:?}",
        b.inputs.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    // Tidy put every producer left of its readers.
    for (from, to, _) in &model.edges {
        let (a, b) = (
            c.node_box(&Dag::id_of(*from)).unwrap(),
            c.node_box(&Dag::id_of(*to)).unwrap(),
        );
        assert!(a.pos.x < b.pos.x, "{from} -> {to}");
    }
}

#[test]
fn editing_is_rejected() {
    let Some(mut ui) = rig("deps_reject") else {
        return;
    };
    let before = ui
        .world()
        .resource::<ReadOnlyGraph>()
        .editor
        .current()
        .unwrap()
        .graph
        .clone();
    let env = EditEnv {
        library: ui.world().resource::<ReadOnlyGraph>().library.clone(),
        ..Default::default()
    };
    // The model: every command that would edit is rejected.
    let w = ui.world_mut();
    let mut ro = w.resource_mut::<ReadOnlyGraph>();
    for cmd in [
        NodesPanelCommand::Move {
            nodes: vec![("n0".into(), (900.0, 900.0))],
            is_final: true,
        },
        NodesPanelCommand::Delete {
            nodes: vec!["n1".into()],
            wires: Vec::new(),
        },
        NodesPanelCommand::Tidy {
            selection_only: false,
            sizes: Vec::new(),
        },
    ] {
        assert!(
            matches!(ro.editor.apply(cmd.clone(), &env), Outcome::Rejected(_)),
            "{cmd:?}"
        );
    }
    assert_eq!(ro.editor.current().unwrap().graph, before);
    // A real pointer: dragging a node pans (it never moves the node), and the shader graph
    // editor never hears of it.
    let (viewport, node, title) = {
        let w = ui.world_mut();
        let mut q = w.query::<(Entity, &NodeCanvas)>();
        let (e, c) = q.iter(w).find(|(_, c)| c.read_only).unwrap();
        let b = &c.boxes[0];
        (e, b.id.clone(), c.title_view(&b.id).unwrap())
    };
    let rect = ui.rect_of(viewport);
    let from = rect.min + title;
    let pos_before = {
        let w = ui.world_mut();
        let mut q = w.query::<&NodeCanvas>();
        q.iter(w)
            .find(|c| c.read_only)
            .unwrap()
            .node_box(&node)
            .unwrap()
            .pos
    };
    ui.drag(from, from + Vec2::new(60.0, 40.0));
    ui.wait_frames(4);
    let w = ui.world_mut();
    let mut q = w.query::<&NodeCanvas>();
    let c = q.iter(w).find(|c| c.read_only).unwrap();
    assert_eq!(
        c.node_box(&node).unwrap().pos,
        pos_before,
        "the node did not move"
    );
    // The shader graph editor never heard of it: no session, no command applied.
    assert_eq!(w.resource::<GraphEditor>().sessions().count(), 0);
    assert!(w.resource::<GraphEditor>().last.is_none());
    assert_eq!(
        w.resource::<ReadOnlyGraph>()
            .editor
            .current()
            .unwrap()
            .graph,
        before
    );
}

#[test]
fn a_click_selects_and_a_double_click_opens_the_job() {
    let Some(mut ui) = rig("deps_select") else {
        return;
    };
    // A job with the node's name.
    let cull = ui
        .world_mut()
        .spawn((
            JobStatus::Ready,
            JobSchedule {
                stage: GpuStage::BeforePrepass,
                rank: 2,
                batch: 0,
                name: "cull_grass".into(),
                scheduled: true,
            },
        ))
        .id();
    ui.wait_frames(4);
    let (viewport, id, title) = {
        let g = ui.world().resource::<InspectorModel>().graph.clone();
        let i = g.nodes.iter().position(|n| n.name == "cull_grass").unwrap();
        let id = Dag::id_of(i);
        let w = ui.world_mut();
        let mut q = w.query::<(Entity, &NodeCanvas)>();
        let (e, c) = q.iter(w).find(|(_, c)| c.read_only).unwrap();
        (e, id.clone(), c.title_view(&id).unwrap())
    };
    let at = ui.rect_of(viewport).min + title;
    ui.click_at(at);
    ui.wait_frames(6);
    assert_eq!(
        ui.world().resource::<DependenciesUi>().selected.as_deref(),
        Some("cull_grass")
    );
    assert_eq!(ui.world().resource::<InspectorUi>().job, Some(cull));
    let sel = ui
        .world()
        .resource::<ReadOnlyGraph>()
        .editor
        .current()
        .unwrap()
        .selection
        .nodes
        .clone();
    assert!(sel.contains(&id), "{sel:?}");
    ui.double_click_at(at);
    ui.wait_frames(8);
    assert_eq!(ui.world().resource::<InspectorUi>().panel, Panel::Compute);
}

#[test]
fn the_dependencies_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let Some(mut ui) = rig("deps_golden") else {
        return;
    };
    ui.key(KeyCode::KeyF);
    ui.wait_frames(10);
    ui.golden(
        "dependencies_comfortable_canvas",
        Crop::Id("dependencies.canvas", 0.0),
        tol,
    );
}
