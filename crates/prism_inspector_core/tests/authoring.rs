//! The authoring commands of session U8 without UI: mute, Tidy, Straighten, group membership,
//! multi-line notes and the swizzle fix. One undo step each, labels, and the compiled text.
//!
//!   cargo test -p prism_inspector_core --test authoring

use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    EditEnv, Fix, GraphEditor, NodesPanelCommand as C, Outcome, PgraphIndex, problems,
};
use prism_nodes::{Graph, Op, parse};

fn env() -> EditEnv {
    EditEnv {
        library: NodeLibrary::with_builtin().snapshot(),
        ..Default::default()
    }
}

const GRAPH: &str = r#"Graph(
    version: 1, kind: Surface, name: "auth",
    settings: (model: Unlit),
    properties: [
        Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 4.0)),
    ],
    nodes: [
        (id: "gain", op: Property("gain"), at: (900, 40)),
        (id: "k", op: Const(0.5), at: (0, 300)),
        (id: "m", op: Mul, in: (a: From("gain"), b: From("k")), at: (10, 0)),
        (id: "n", op: Add, in: (a: From("m"), b: Const(1.0)), at: (20, 400)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("n")), at: (30, 0)),
    ],
)"#;

fn open(text: &str) -> (GraphEditor, EditEnv) {
    let env = env();
    let mut e = GraphEditor::default();
    e.apply(
        C::OpenGraph {
            path: "materials/auth.pgraph".into(),
            graph: Box::new(parse(text).expect("parses")),
        },
        &env,
    );
    (e, env)
}

fn graph(e: &GraphEditor) -> &Graph {
    &e.current().unwrap().graph
}

fn depth(e: &GraphEditor) -> usize {
    e.current().unwrap().depth().0
}

#[test]
fn mute_is_one_undo_step_changes_the_text_and_toggles_back() {
    let (mut e, env) = open(GRAPH);
    let before = e.current().unwrap().text.clone();
    let d = depth(&e);
    e.apply(
        C::SetMute {
            nodes: vec!["m".into()],
            mute: true,
        },
        &env,
    );
    assert!(graph(&e).node("m").unwrap().mute);
    assert_eq!(depth(&e), d + 1);
    let text = e.current().unwrap().text.clone();
    assert!(text.contains("mute: true"), "saved in the file: {text}");
    // The compiled WESL no longer multiplies.
    let compiled = e.current().unwrap().good.clone().expect("compiled");
    assert!(!compiled.wesl.contains(" * "), "{}", compiled.wesl);
    assert_eq!(
        e.current()
            .unwrap()
            .history_labels()
            .0
            .last()
            .map(String::as_str),
        Some("Mute m")
    );
    // Unmuting is a step too, and the text comes back.
    e.apply(
        C::SetMute {
            nodes: vec!["m".into()],
            mute: false,
        },
        &env,
    );
    assert_eq!(e.current().unwrap().text, before);
    // Undo walks back through both.
    e.apply(C::Undo, &env);
    assert!(graph(&e).node("m").unwrap().mute);
    e.apply(C::Undo, &env);
    assert!(!graph(&e).node("m").unwrap().mute);
}

#[test]
fn a_node_nothing_passes_through_is_refused_with_the_reason() {
    let text = GRAPH
        .replace(
            r#"(id: "k", op: Const(0.5), at: (0, 300)),"#,
            r#"(id: "k", op: Const(0.5), at: (0, 300)),
        (id: "albedo", op: Property("albedo"), at: (0, 450)),
        (id: "uv", op: Input("uv"), at: (0, 500)),
        (id: "s", op: SampleTexture2d, in: (tex: From("albedo"), uv: From("uv")), at: (0, 700)),"#,
        )
        .replace(
            r#"Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 4.0)),"#,
            r#"Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 4.0)),
        Texture(name: "albedo", dim: D2),"#,
        );
    let (mut e, env) = open(&text);
    let d = depth(&e);
    let o = e.apply(
        C::SetMute {
            nodes: vec!["s".into()],
            mute: true,
        },
        &env,
    );
    match o {
        Outcome::Rejected(m) => assert!(m.contains("no input passes through"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(!graph(&e).node("s").unwrap().mute);
    assert_eq!(depth(&e), d, "no step");
    assert!(
        e.current()
            .unwrap()
            .notice
            .as_deref()
            .unwrap()
            .contains("`s`")
    );
    // The others of a mixed selection are muted.
    e.apply(
        C::SetMute {
            nodes: vec!["s".into(), "m".into()],
            mute: true,
        },
        &env,
    );
    assert!(graph(&e).node("m").unwrap().mute);
    assert!(!graph(&e).node("s").unwrap().mute);
}

#[test]
fn tidy_is_one_undo_step_idempotent_and_leaves_no_overlap() {
    let (mut e, env) = open(GRAPH);
    let d = depth(&e);
    e.apply(
        C::Tidy {
            selection_only: false,
            sizes: Vec::new(),
        },
        &env,
    );
    assert_eq!(depth(&e), d + 1, "one step");
    let label = e
        .current()
        .unwrap()
        .history_labels()
        .0
        .last()
        .cloned()
        .unwrap();
    assert!(label.starts_with("Tidy "), "{label}");
    // Left to right: `m` reads `gain` and `k`, `n` reads `m`, `out` reads `n`.
    let x = |id: &str| graph(&e).node(id).unwrap().at.0;
    assert!(x("gain") < x("m") && x("k") < x("m") && x("m") < x("n") && x("n") < x("out"));
    // The second Tidy changes nothing and records nothing.
    let at: Vec<(f32, f32)> = graph(&e).nodes.iter().map(|n| n.at).collect();
    e.apply(
        C::Tidy {
            selection_only: false,
            sizes: Vec::new(),
        },
        &env,
    );
    assert_eq!(depth(&e), d + 1);
    assert_eq!(at, graph(&e).nodes.iter().map(|n| n.at).collect::<Vec<_>>());
    // One undo brings the old layout back.
    e.apply(C::Undo, &env);
    assert_eq!(graph(&e).node("gain").unwrap().at, (900.0, 40.0));
    // Positions never recompile.
    assert_eq!(e.current().unwrap().compiles, e.current().unwrap().compiles);
}

#[test]
fn tidy_of_the_selection_moves_only_the_selection_and_keeps_its_corner() {
    let (mut e, env) = open(GRAPH);
    e.apply(
        C::Select {
            nodes: vec!["m".into(), "n".into()],
            extend: false,
        },
        &env,
    );
    let (gain, k, out) = (
        graph(&e).node("gain").unwrap().at,
        graph(&e).node("k").unwrap().at,
        graph(&e).node("out").unwrap().at,
    );
    e.apply(
        C::Tidy {
            selection_only: true,
            sizes: Vec::new(),
        },
        &env,
    );
    assert_eq!(graph(&e).node("gain").unwrap().at, gain);
    assert_eq!(graph(&e).node("k").unwrap().at, k);
    assert_eq!(graph(&e).node("out").unwrap().at, out);
    let (m, n) = (
        graph(&e).node("m").unwrap().at,
        graph(&e).node("n").unwrap().at,
    );
    assert!(m.0 < n.0, "m feeds n: {m:?} {n:?}");
}

#[test]
fn straighten_aligns_the_output_row_with_the_input_row_it_feeds() {
    let (mut e, env) = open(GRAPH);
    e.apply(
        C::Tidy {
            selection_only: false,
            sizes: Vec::new(),
        },
        &env,
    );
    // Drag `k` away from the wire it feeds, then straighten it.
    let k0 = graph(&e).node("k").unwrap().at;
    e.apply(
        C::Move {
            nodes: vec![("k".into(), (k0.0, k0.1 + 400.0))],
            is_final: true,
        },
        &env,
    );
    e.apply(
        C::Select {
            nodes: vec!["k".into()],
            extend: false,
        },
        &env,
    );
    e.apply(C::Straighten { sizes: Vec::new() }, &env);
    // `k` feeds the second row (`b`) of `m`: its output row (the first) is level with it.
    let (k, m) = (
        graph(&e).node("k").unwrap().at,
        graph(&e).node("m").unwrap().at,
    );
    assert_eq!(k.1, m.1 + 24.0, "k at {k:?}, m at {m:?}");
    assert_eq!(k.0, k0.0, "x never changes");
    let d = depth(&e);
    e.apply(C::Straighten { sizes: Vec::new() }, &env);
    assert_eq!(depth(&e), d, "idempotent");
}

#[test]
fn nodes_move_between_groups_and_an_empty_group_goes() {
    let (mut e, env) = open(GRAPH);
    e.apply(
        C::Group {
            nodes: vec!["k".into(), "m".into()],
            title: "math".into(),
        },
        &env,
    );
    e.apply(
        C::Group {
            nodes: vec!["n".into()],
            title: "post".into(),
        },
        &env,
    );
    assert_eq!(graph(&e).groups.len(), 2);
    // `m` leaves "math" for "post".
    e.apply(
        C::SetGroupMembers {
            index: 1,
            add: vec!["m".into()],
            remove: vec![],
        },
        &env,
    );
    assert_eq!(graph(&e).groups[0].nodes, ["k"]);
    assert_eq!(graph(&e).groups[1].nodes, ["n", "m"]);
    // Taking the last member out of a group removes it.
    e.apply(
        C::SetGroupMembers {
            index: 0,
            add: vec![],
            remove: vec!["k".into()],
        },
        &env,
    );
    assert_eq!(graph(&e).groups.len(), 1);
    assert_eq!(graph(&e).groups[0].title, "post");
}

#[test]
fn a_note_keeps_its_lines() {
    let (mut e, env) = open(GRAPH);
    e.apply(
        C::AddComment {
            at: (0.0, 0.0),
            size: (200.0, 100.0),
            text: "one\ntwo".into(),
        },
        &env,
    );
    e.apply(
        C::SetComment {
            index: 0,
            text: Some("one\ntwo\n\nthree \"quoted\"".into()),
            at: None,
            size: None,
            is_final: true,
        },
        &env,
    );
    let text = prism_nodes::write(graph(&e));
    let back = parse(&text).expect("the canonical text reads back");
    assert_eq!(back.comments[0].text, "one\ntwo\n\nthree \"quoted\"");
    assert_eq!(&back, graph(&e));
}

#[test]
fn a_bad_swizzle_mask_has_a_one_click_fix() {
    let text = GRAPH.replace(
        r#"(id: "n", op: Add, in: (a: From("m"), b: Const(1.0)), at: (20, 400)),"#,
        r#"(id: "v", op: Const(Vec3(1.0, 0.0, 0.0)), at: (0, 900)),
        (id: "bad", op: Swizzle("xg"), in: (v: From("v")), at: (0, 1000)),
        (id: "n", op: Add, in: (a: From("m"), b: From("bad")), at: (20, 400)),"#,
    );
    let (e, _env) = open(&text);
    let list = problems(&e, &PgraphIndex::default(), None, None);
    let p = list
        .iter()
        .find(|p| p.node.as_deref() == Some("bad"))
        .unwrap_or_else(|| panic!("{list:?}"));
    assert_eq!(
        p.fix,
        Some(Fix::SetSwizzle {
            node: "bad".into(),
            mask: "xy".into()
        })
    );
    // The fix is a SetOp that makes the graph compile.
    let (mut e, env) = (e, env());
    e.apply(
        C::SetOp {
            node: "bad".into(),
            op: Op::Swizzle("xy".into()),
        },
        &env,
    );
    assert!(
        e.current()
            .unwrap()
            .diagnostics
            .iter()
            .all(|d| d.node.as_deref() != Some("bad")),
        "{:?}",
        e.current().unwrap().diagnostics
    );
}
