//! The shader graph editor's model without UI (`prism_inspector_core::graph`, session G5): a
//! material built from scratch with commands, undone and redone, the rules of a wire, the
//! history, the cost of a snapshot of a 500-node graph, and `ApplyGraph` against the pixels.
//!
//!   cargo test -p prism_inspector_core --test graph_editor -- --nocapture

use bevy::asset::LoadState;
use bevy::prelude::*;
use prism_asset::NodeLibrary;
use prism_asset::prelude::*;
use prism_inspector_core::graph::{
    EditEnv, GraphEditor, NodesPanelCommand as C, Outcome, Source, Target,
};
use prism_inspector_core::{HISTORY_LIMIT, InspectorCorePlugin};
use prism_nodes::{Graph, Kind, Lit, Node, Op, Ty, Wire, parse};
use prism_test::{
    GpuTestConfig, GpuTestContext, PreviewScene, PreviewSession, PreviewSettings, Rgba8Image,
};

fn env() -> EditEnv {
    EditEnv {
        library: NodeLibrary::with_builtin().snapshot(),
        ..Default::default()
    }
}

fn new_editor() -> (GraphEditor, EditEnv) {
    let env = env();
    let mut e = GraphEditor::default();
    e.apply(
        C::OpenGraph {
            path: "materials/demo.pgraph".into(),
            graph: Box::new(Graph::new("demo", Kind::Surface)),
        },
        &env,
    );
    (e, env)
}

fn added(o: Outcome) -> String {
    match o {
        Outcome::Added(id) => id,
        other => panic!("expected a new node, got {other:?}"),
    }
}

fn add(e: &mut GraphEditor, env: &EditEnv, key: &str, at: (f32, f32)) -> String {
    added(e.apply(
        C::AddNode {
            key: key.into(),
            at,
            from: None,
        },
        env,
    ))
}

fn graph(e: &GraphEditor) -> &Graph {
    &e.current().expect("a graph is open").graph
}

#[test]
fn a_material_built_from_scratch_compiles_and_undo_redo_walk_back() {
    let (mut e, env) = new_editor();
    let out = add(&mut e, &env, "op:SurfaceOutput", (400.0, 0.0));
    assert_eq!(out, "out");
    assert!(
        e.current().unwrap().text.contains("SurfaceOutput"),
        "the canonical text has the node"
    );
    let color = add(&mut e, &env, "const:Color", (0.0, 0.0));
    e.apply(
        C::SetConst {
            node: color.clone(),
            port: None,
            value: Lit::Rgba([0.8, 0.2, 0.1, 1.0]),
            is_final: true,
        },
        &env,
    );
    let mul = add(&mut e, &env, "op:Mul", (200.0, 0.0));
    assert_eq!(
        e.apply(
            C::Connect {
                from: Source::new(&color, "out"),
                to: Target::new(&mul, "a"),
            },
            &env
        ),
        Outcome::Done
    );
    e.apply(
        C::SetConst {
            node: mul.clone(),
            port: Some("b".into()),
            value: Lit::F32(0.5),
            is_final: true,
        },
        &env,
    );
    assert_eq!(
        e.apply(
            C::Connect {
                from: Source::new(&mul, "out"),
                to: Target::new(&out, "base_color"),
            },
            &env
        ),
        Outcome::Done,
        "a vec4 into a vec3 input truncates"
    );
    let s = e.current().unwrap();
    assert!(s.ok, "diagnostics: {:?}", s.diagnostics);
    assert!(
        s.text.contains("Rgba(0.8, 0.2, 0.1, 1.0)"),
        "the canonical text: {}",
        s.text
    );
    let compiled = s.key;
    assert!(compiled.is_some());
    // The types of the wires are known.
    assert_eq!(s.types[&mul][0].1, Ty::VEC4);

    // Seven commands, seven steps back to the empty graph and forward again.
    let depth = e.current().unwrap().depth().0;
    assert_eq!(depth, 7, "one step per command that changed the graph");
    for _ in 0..depth {
        assert_eq!(e.apply(C::Undo, &env), Outcome::Done);
    }
    assert!(graph(&e).nodes.is_empty());
    assert!(matches!(e.apply(C::Undo, &env), Outcome::Rejected(_)));
    for _ in 0..depth {
        assert_eq!(e.apply(C::Redo, &env), Outcome::Done);
    }
    let s = e.current().unwrap();
    assert_eq!(s.graph.nodes.len(), 3);
    assert_eq!(s.key, compiled, "redo gives the same shader text");
}

#[test]
fn a_drag_is_one_undo_step() {
    let (mut e, env) = new_editor();
    let n = add(&mut e, &env, "op:Add", (0.0, 0.0));
    let before = e.current().unwrap().depth().0;
    let compiles = e.current().unwrap().compiles;
    for k in 1..=10 {
        e.apply(
            C::Move {
                nodes: vec![(n.clone(), (8.0 * k as f32, 0.0))],
                is_final: k == 10,
            },
            &env,
        );
    }
    let s = e.current().unwrap();
    assert_eq!(s.depth().0, before + 1, "ten moves, one step");
    assert_eq!(s.compiles, compiles, "moving a node compiles nothing");
    assert_eq!(graph(&e).node(&n).unwrap().at, (80.0, 0.0));
    e.apply(C::Undo, &env);
    assert_eq!(
        graph(&e).node(&n).unwrap().at,
        (0.0, 0.0),
        "back to the start of the drag"
    );
    // The same for a slider.
    let c = added(e.apply(
        C::AddOp {
            op: Op::Const(Lit::F32(0.0)),
            label: None,
            at: (0.0, 40.0),
        },
        &env,
    ));
    let steps = e.current().unwrap().depth().0;
    for k in 1..=5 {
        e.apply(
            C::SetConst {
                node: c.clone(),
                port: None,
                value: Lit::F32(k as f32 * 0.1),
                is_final: k == 5,
            },
            &env,
        );
    }
    assert_eq!(e.current().unwrap().depth().0, steps + 1);
}

#[test]
fn a_wire_never_loops_misses_a_port_or_breaks_the_types() {
    let (mut e, env) = new_editor();
    let a = add(&mut e, &env, "op:Add", (0.0, 0.0));
    let b = add(&mut e, &env, "op:Mul", (200.0, 0.0));
    e.apply(
        C::Connect {
            from: Source::new(&a, "out"),
            to: Target::new(&b, "a"),
        },
        &env,
    );
    let steps = e.current().unwrap().depth().0;
    let rejected = |o: Outcome| match o {
        Outcome::Rejected(m) => m,
        other => panic!("expected a rejection, got {other:?}"),
    };
    let loop_ = rejected(e.apply(
        C::Connect {
            from: Source::new(&b, "out"),
            to: Target::new(&a, "a"),
        },
        &env,
    ));
    assert!(loop_.contains("loop"), "{loop_}");
    assert!(
        rejected(e.apply(
            C::Connect {
                from: Source::new(&a, "out"),
                to: Target::new(&a, "b"),
            },
            &env
        ))
        .contains("itself")
    );
    assert!(
        rejected(e.apply(
            C::Connect {
                from: Source::new(&a, "out"),
                to: Target::new(&b, "nope"),
            },
            &env
        ))
        .contains("no input")
    );
    // A texture does not go into a number.
    let tex = e.apply(
        C::AddOp {
            op: Op::Const(Lit::Bool(true)),
            label: None,
            at: (0.0, 100.0),
        },
        &env,
    );
    let flag = added(tex);
    assert!(
        rejected(e.apply(
            C::Connect {
                from: Source::new(&flag, "out"),
                to: Target::new(&b, "b"),
            },
            &env
        ))
        .contains("does not take")
    );
    // Refused commands are not steps.
    assert_eq!(
        e.current().unwrap().depth().0,
        steps + 1,
        "only the bool const"
    );
}

#[test]
fn a_type_error_on_the_input_refuses_the_wire_and_keeps_the_graph() {
    let (mut e, env) = new_editor();
    let v2 = added(e.apply(
        C::AddOp {
            op: Op::Const(Lit::Vec(vec![1.0, 2.0])),
            label: None,
            at: (0.0, 0.0),
        },
        &env,
    ));
    let v3 = added(e.apply(
        C::AddOp {
            op: Op::Const(Lit::Vec(vec![1.0, 2.0, 3.0])),
            label: None,
            at: (0.0, 50.0),
        },
        &env,
    ));
    let mix = add(&mut e, &env, "op:Mix", (200.0, 0.0));
    assert_eq!(
        e.apply(
            C::Connect {
                from: Source::new(&v3, "out"),
                to: Target::new(&mix, "a"),
            },
            &env
        ),
        Outcome::Done
    );
    let before = graph(&e).clone();
    let steps = e.current().unwrap().depth();
    // `Mix` is `T`: a vec2 on `b` next to a vec3 on `a` does not type.
    let r = e.apply(
        C::Connect {
            from: Source::new(&v2, "out"),
            to: Target::new(&mix, "b"),
        },
        &env,
    );
    assert!(matches!(r, Outcome::Rejected(_)), "{r:?}");
    assert_eq!(*graph(&e), before);
    assert_eq!(e.current().unwrap().depth(), steps);
}

#[test]
fn adding_from_a_wire_connects_the_first_input_the_value_fits() {
    let (mut e, env) = new_editor();
    let c = add(&mut e, &env, "const:Color", (0.0, 0.0));
    let n = added(e.apply(
        C::AddNode {
            key: "op:Normalize".into(),
            at: (200.0, 0.0),
            from: Some(Source::new(&c, "out")),
        },
        &env,
    ));
    let node = graph(&e).node(&n).unwrap();
    assert!(
        matches!(node.inputs.get("v").map(|p| &p.wire), Some(Wire::From(src, None)) if *src == c),
        "{node:?}"
    );
    // One step: the node and its wire.
    assert_eq!(e.current().unwrap().depth().0, 2);
    e.apply(C::Undo, &env);
    assert!(graph(&e).node(&n).is_none());
    // A palette entry that has no input the value fits is refused.
    let r = e.apply(
        C::AddNode {
            key: "op:Pi".into(),
            at: (0.0, 0.0),
            from: Some(Source::new(&c, "out")),
        },
        &env,
    );
    assert!(matches!(r, Outcome::Rejected(_)), "{r:?}");
}

#[test]
fn delete_takes_the_wires_with_it_and_reconnect_moves_one() {
    let (mut e, env) = new_editor();
    let a = add(&mut e, &env, "op:Add", (0.0, 0.0));
    let b = add(&mut e, &env, "op:Mul", (200.0, 0.0));
    let c = add(&mut e, &env, "op:Sub", (200.0, 100.0));
    e.apply(
        C::Connect {
            from: Source::new(&a, "out"),
            to: Target::new(&b, "a"),
        },
        &env,
    );
    // Moving the wire to another input is one step.
    let steps = e.current().unwrap().depth().0;
    e.apply(
        C::Reconnect {
            from: Source::new(&a, "out"),
            old: Target::new(&b, "a"),
            new: Some(Target::new(&c, "a")),
        },
        &env,
    );
    assert_eq!(e.current().unwrap().depth().0, steps + 1);
    assert!(graph(&e).node(&b).unwrap().inputs.get("a").is_none());
    assert!(graph(&e).node(&c).unwrap().inputs.get("a").is_some());
    // Dropping it on empty canvas deletes it.
    e.apply(
        C::Reconnect {
            from: Source::new(&a, "out"),
            old: Target::new(&c, "a"),
            new: None,
        },
        &env,
    );
    assert!(graph(&e).node(&c).unwrap().inputs.get("a").is_none());
    // Delete a node: the wires that read it go.
    e.apply(
        C::Connect {
            from: Source::new(&a, "out"),
            to: Target::new(&b, "b"),
        },
        &env,
    );
    e.apply(
        C::Group {
            nodes: vec![a.clone(), b.clone()],
            title: "pair".into(),
        },
        &env,
    );
    e.apply(
        C::Delete {
            nodes: vec![a.clone()],
            wires: vec![],
        },
        &env,
    );
    assert!(graph(&e).node(&a).is_none());
    assert!(graph(&e).node(&b).unwrap().inputs.get("b").is_none());
    assert_eq!(
        graph(&e).groups[0].nodes,
        std::slice::from_ref(&b),
        "the group lost the node"
    );
}

#[test]
fn the_history_keeps_a_hundred_steps_and_selection_is_a_command() {
    let (mut e, env) = new_editor();
    for k in 0..HISTORY_LIMIT + 20 {
        add(&mut e, &env, "op:Add", (k as f32, 0.0));
    }
    assert_eq!(e.current().unwrap().depth().0, HISTORY_LIMIT);
    // Selection.
    let ids: Vec<String> = graph(&e)
        .nodes
        .iter()
        .take(3)
        .map(|n| n.id.clone())
        .collect();
    e.apply(
        C::Select {
            nodes: vec![ids[0].clone()],
            extend: false,
        },
        &env,
    );
    e.apply(
        C::Select {
            nodes: vec![ids[1].clone()],
            extend: true,
        },
        &env,
    );
    assert_eq!(e.current().unwrap().selection.nodes.len(), 2);
    e.apply(
        C::Select {
            nodes: vec![ids[0].clone()],
            extend: true,
        },
        &env,
    );
    assert_eq!(
        e.current().unwrap().selection.nodes.len(),
        1,
        "extend toggles"
    );
    e.apply(C::SelectAll, &env);
    assert_eq!(
        e.current().unwrap().selection.nodes.len(),
        HISTORY_LIMIT + 20
    );
    e.apply(C::ClearSelection, &env);
    assert!(e.current().unwrap().selection.is_empty());
}

/// A 500-node graph shaped like a real one: chains of arithmetic fed by constants.
fn big_graph(n: usize) -> Graph {
    let mut g = Graph::new("big", Kind::Surface);
    for i in 0..n {
        let mut node = Node::new(&format!("n{i}"), if i % 2 == 0 { Op::Add } else { Op::Mul })
            .at((i % 25) as f32 * 200.0, (i / 25) as f32 * 80.0);
        if i >= 25 {
            node = node.with("a", Wire::from(&format!("n{}", i - 25)));
        }
        if i % 7 == 0 && i >= 1 {
            node = node.with("b", Wire::from(&format!("n{}", i - 1)));
        }
        g.nodes.push(node);
    }
    g.nodes.push(
        Node::new("out", Op::SurfaceOutput).with("base_color", Wire::from(&format!("n{}", n - 1))),
    );
    g
}

#[test]
fn a_snapshot_of_a_500_node_graph_is_cheap() {
    let g = big_graph(500);
    let start = std::time::Instant::now();
    const N: u32 = 200;
    let mut keep = Vec::new();
    for _ in 0..N {
        keep.push(g.clone());
    }
    let per = start.elapsed().as_secs_f64() * 1000.0 / N as f64;
    println!(
        "RESULT clone of a 500-node graph: {per:.3} ms (debug build; the history keeps up to 100)"
    );
    drop(keep);
    // A wall-clock bound, loose on purpose (a debug build on a busy machine): a snapshot per
    // edit must stay far below a 16 ms frame.
    assert!(per < 4.0, "{per} ms per clone");

    // The same graph through the model: opening compiles it; a move compiles nothing.
    let env = env();
    let mut e = GraphEditor::default();
    e.apply(
        C::OpenGraph {
            path: "materials/big.pgraph".into(),
            graph: Box::new(g),
        },
        &env,
    );
    let s = e.current().unwrap();
    println!(
        "RESULT open + type + compile of a 500-node graph: {:.2} ms (debug build), ok {}",
        s.compile_ms, s.ok
    );
    let t = std::time::Instant::now();
    e.apply(
        C::Move {
            nodes: vec![("n3".into(), (1.0, 1.0))],
            is_final: true,
        },
        &env,
    );
    println!(
        "RESULT first move (one clone for the history): {:.3} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
}

// --- ApplyGraph against the pixels ---------------------------------------------------------

const DEMO: &str = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "editor_demo",
    host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [],
    nodes: [
        (id: "out", op: SurfaceOutput, in: (base_color: Const((0.5, 0.5, 0.5))), at: (400, 0)),
    ],
)
"#;
const DEMO_PATH: &str = "materials/editor_demo.pgraph";

fn center(img: &Rgba8Image) -> [u8; 3] {
    let (w, h) = (img.width as usize, img.height as usize);
    let i = ((h / 2) * w + w / 2) * 4;
    [img.data[i], img.data[i + 1], img.data[i + 2]]
}

fn capture(gpu: &mut GpuTestContext, s: &PreviewSession) -> Rgba8Image {
    gpu.update_n(12);
    gpu.preview_capture(s)
}

#[test]
fn apply_graph_replaces_the_shader_and_the_pixels_follow() {
    let name = "apply_graph_replaces_the_shader_and_the_pixels_follow";
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    fs.write(DEMO_PATH, DEMO);
    gpu.app()
        .add_plugins((DynamicSurfaceMaterialPlugin, InspectorCorePlugin));
    // This test is about the pixels following the commands, not about the debounce (see
    // `tests/graph_tools.rs`): apply at once.
    gpu.world_mut().resource_mut::<GraphEditor>().debounce_secs = 0.0;
    let h: Handle<DynamicSurfaceMaterial> = gpu
        .world()
        .resource::<AssetServer>()
        .load(DEMO_PATH.to_string());
    let id = h.id().untyped();
    gpu.update_until("loading the demo graph", 900, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    let hh = h.clone();
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                DynamicMaterial3d(hh),
                a.transforms[0],
            ));
        },
    );
    let grey = capture(&mut gpu, &session);
    let c0 = center(&grey);
    println!("grey sphere center {c0:?}");
    assert!((c0[0] as i32 - c0[1] as i32).abs() < 3, "grey: {c0:?}");

    let send = |gpu: &mut GpuTestContext, c: C| {
        gpu.world_mut().write_message(c);
        gpu.update_n(2);
    };
    send(
        &mut gpu,
        C::OpenGraph {
            path: DEMO_PATH.into(),
            graph: Box::new(parse(DEMO).unwrap()),
        },
    );
    send(
        &mut gpu,
        C::AddNode {
            key: "const:Color".into(),
            at: (0.0, 0.0),
            from: None,
        },
    );
    send(
        &mut gpu,
        C::SetConst {
            node: "color".into(),
            port: None,
            value: Lit::Rgba([1.0, 0.05, 0.05, 1.0]),
            is_final: true,
        },
    );
    send(
        &mut gpu,
        C::Connect {
            from: Source::new("color", "out"),
            to: Target::new("out", "base_color"),
        },
    );
    let red = capture(&mut gpu, &session);
    let c1 = center(&red);
    println!("red sphere center {c1:?}");
    assert!(
        c1[0] > 150 && c1[1] < 80,
        "the wire changed the shader: {c1:?}"
    );
    {
        let ed = gpu.world().resource::<GraphEditor>();
        let s = ed.current().unwrap();
        assert!(s.ok, "{:?}", s.diagnostics);
        assert!(s.applies >= 1, "the shader asset was replaced");
    }
    // Moving a node changes no text: no new shader.
    let applies = gpu
        .world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .applies;
    send(
        &mut gpu,
        C::Move {
            nodes: vec![("color".into(), (40.0, 8.0))],
            is_final: true,
        },
    );
    assert_eq!(
        gpu.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .applies,
        applies
    );
    // Undo the wire, then the value, then the node: grey again, exactly.
    for _ in 0..4 {
        send(&mut gpu, C::Undo);
    }
    let back = capture(&mut gpu, &session);
    assert_eq!(center(&back), c0, "undo brings the grey back");
    send(&mut gpu, C::Redo);
    send(&mut gpu, C::Redo);
    send(&mut gpu, C::Redo);
    let again = capture(&mut gpu, &session);
    assert!(
        center(&again)[0] > 150,
        "redo brings the red back: {:?}",
        center(&again)
    );
}

/// Every step of a graph carries a label that the History tab lists (session U5), a drag is one
/// step, and the position moves with undo and redo.
#[test]
fn graph_steps_are_labeled_for_the_history_tab() {
    let (mut e, env) = new_editor();
    let out = add(&mut e, &env, "op:SurfaceOutput", (400.0, 0.0));
    let color = add(&mut e, &env, "const:Color", (0.0, 0.0));
    let mul = add(&mut e, &env, "op:Mul", (200.0, 0.0));
    e.apply(
        C::Connect {
            from: Source::new(&color, "out"),
            to: Target::new(&mul, "a"),
        },
        &env,
    );
    for (i, fin) in [(1.0, false), (2.0, false), (3.0, true)] {
        e.apply(
            C::Move {
                nodes: vec![
                    (mul.clone(), (200.0 + i * 10.0, 0.0)),
                    (color.clone(), (i, 0.0)),
                ],
                is_final: fin,
            },
            &env,
        );
    }
    e.apply(
        C::Delete {
            nodes: vec![mul.clone()],
            wires: vec![],
        },
        &env,
    );
    let view = e.history_view("materials/demo.pgraph");
    assert_eq!(
        view.labels,
        [
            "Add SurfaceOutput".to_string(),
            "Add Color".to_string(),
            "Add Mul".to_string(),
            format!("Connect {color}.out → {mul}.a"),
            "Move 2 nodes".to_string(),
            "Delete 1 node".to_string(),
        ],
        "the drag is one step; out = {out}"
    );
    assert_eq!(view.applied, 6);
    e.apply(C::Undo, &env);
    e.apply(C::Undo, &env);
    let v = e.history_view("materials/demo.pgraph");
    assert_eq!(v.applied, 4);
    assert_eq!(
        v.undo_label(),
        Some(format!("Connect {color}.out → {mul}.a").as_str())
    );
    assert_eq!(v.redo_label(), Some("Move 2 nodes"));
    // A new edit drops the redo steps (and their labels).
    add(&mut e, &env, "op:Add", (0.0, 100.0));
    let v = e.history_view("materials/demo.pgraph");
    assert_eq!(v.labels.len(), 5);
    assert!(!v.can_redo());
}
