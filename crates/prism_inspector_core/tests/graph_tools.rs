//! The graph editor's tools without UI (`prism_inspector_core::graph`, session G6): node controls
//! as commands (label, swizzle mask, switch condition), Promote to property, editing the
//! properties and settings, copy, cut, paste and duplicate through a fragment, groups, comments
//! and reroutes, the "Route through custom" fix, Save and Save as, and the hand-written light
//! module in the editor's store. None of it needs a window.
//!
//!   cargo test -p prism_inspector_core --test graph_tools

use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    EditEnv, GraphEditor, NodesPanelCommand as C, Outcome, Target, has_comments, valid_swizzle,
};
use prism_nodes::edit::new_property;
use prism_nodes::store::light_module;
use prism_nodes::{Blend, Graph, Lit, Model, Op, Property, Ty, Wire, parse};

fn env() -> EditEnv {
    EditEnv {
        library: NodeLibrary::with_builtin().snapshot(),
        ..Default::default()
    }
}

const GRAPH: &str = r#"Graph(
    version: 1, kind: Surface, name: "tools",
    settings: (model: Unlit),
    properties: [
        Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 4.0)),
        Variant(name: "fast", ty: Bool, default: false),
        Variant(name: "slow", ty: Bool, default: false),
    ],
    nodes: [
        (id: "k", op: Const(0.5), at: (0, 0)),
        (id: "c", op: Const(Rgba(0.2, 0.4, 0.6, 1.0)), label: "tint", at: (0, 100)),
        (id: "sw", op: Swizzle("xy"), in: (v: From("c")), at: (200, 100)),
        (id: "m", op: Mul, in: (a: From("k"), b: Const(2.0)), at: (200, 0)),
        (id: "mode", op: StaticSwitch("FAST"), in: (on: From("m"), off: Const(0.0)), at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("mode")), at: (600, 0)),
    ],
)"#;

fn open(text: &str) -> (GraphEditor, EditEnv) {
    let env = env();
    let mut e = GraphEditor::default();
    e.apply(
        C::OpenGraph {
            path: "materials/tools.pgraph".into(),
            graph: Box::new(parse(text).expect("parses")),
        },
        &env,
    );
    (e, env)
}

fn graph(e: &GraphEditor) -> &Graph {
    &e.current().unwrap().graph
}

fn rejected(o: Outcome) -> String {
    match o {
        Outcome::Rejected(m) => m,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[test]
fn labels_swizzle_masks_and_switch_conditions_are_commands_with_one_step_each() {
    let (mut e, env) = open(GRAPH);
    let depth = e.current().unwrap().depth().0;
    e.apply(
        C::SetLabel {
            node: "m".into(),
            label: Some("double".into()),
        },
        &env,
    );
    assert_eq!(
        graph(&e).node("m").unwrap().label.as_deref(),
        Some("double")
    );
    assert!(
        e.current().unwrap().text.contains("label: \"double\""),
        "the label is in the canonical text"
    );
    e.apply(
        C::SetLabel {
            node: "m".into(),
            label: Some("  ".into()),
        },
        &env,
    );
    assert_eq!(graph(&e).node("m").unwrap().label, None, "blank clears it");
    e.apply(
        C::SetOp {
            node: "sw".into(),
            op: Op::Swizzle("rg".into()),
        },
        &env,
    );
    assert_eq!(graph(&e).node("sw").unwrap().op, Op::Swizzle("rg".into()));
    e.apply(
        C::SetOp {
            node: "mode".into(),
            op: Op::StaticSwitch("FAST && !SLOW".into()),
        },
        &env,
    );
    assert_eq!(
        graph(&e).node("mode").unwrap().op,
        Op::StaticSwitch("FAST && !SLOW".into())
    );
    assert_eq!(
        e.current().unwrap().depth().0,
        depth + 4,
        "one step per edit"
    );
    // Refusals say why and leave the history alone.
    let before = e.current().unwrap().depth();
    assert!(
        rejected(e.apply(
            C::SetOp {
                node: "sw".into(),
                op: Op::Swizzle("xg".into())
            },
            &env
        ))
        .contains("not mixed")
    );
    assert!(
        rejected(e.apply(
            C::SetOp {
                node: "sw".into(),
                op: Op::Swizzle("xyzwx".into())
            },
            &env
        ))
        .contains("not a swizzle")
    );
    assert!(
        rejected(e.apply(
            C::SetOp {
                node: "sw".into(),
                op: Op::Mul
            },
            &env
        ))
        .contains("can only be replaced")
    );
    assert!(
        rejected(e.apply(
            C::SetOp {
                node: "mode".into(),
                op: Op::StaticSwitch(" ".into())
            },
            &env
        ))
        .contains("needs a condition")
    );
    assert!(
        rejected(e.apply(
            C::SetLabel {
                node: "nope".into(),
                label: None
            },
            &env
        ))
        .contains("no node")
    );
    assert_eq!(e.current().unwrap().depth(), before);
    assert!(valid_swizzle("rgba").is_ok() && valid_swizzle("").is_err());
    // Undo walks back through them.
    for _ in 0..4 {
        e.apply(C::Undo, &env);
    }
    assert_eq!(graph(&e).node("sw").unwrap().op, Op::Swizzle("xy".into()));
}

#[test]
fn promote_makes_the_layout_change_once_and_undo_gives_the_const_back() {
    let (mut e, env) = open(GRAPH);
    let before = e.current().unwrap().applied_seed.clone().expect("a seed");
    assert_eq!(before.params.len(), 1);
    assert_eq!(before.variants.len(), 2);
    let out = e.apply(
        C::Promote {
            node: "k".into(),
            port: None,
        },
        &env,
    );
    assert_eq!(out, Outcome::Added("k".into()), "the new property's name");
    assert_eq!(graph(&e).node("k").unwrap().op, Op::Property("k".into()));
    assert_eq!(graph(&e).properties.len(), 4);
    assert!(
        e.current().unwrap().ok,
        "{:#?}",
        e.current().unwrap().diagnostics
    );
    // The compile that waits holds the new layout: two params.
    let pending = e.current_mut().unwrap().take_pending().unwrap();
    assert_eq!(pending.seed.unwrap().params.len(), 2);
    // An inline constant: a new property node is wired into the input.
    let out = e.apply(
        C::Promote {
            node: "m".into(),
            port: Some("b".into()),
        },
        &env,
    );
    assert_eq!(out, Outcome::Added("m_b".into()));
    assert!(matches!(
        &graph(&e).node("m").unwrap().inputs.get("b").unwrap().wire,
        Wire::From(s, _) if graph(&e).node(s).is_some_and(|n| n.op == Op::Property("m_b".into()))
    ));
    assert!(
        rejected(e.apply(
            C::Promote {
                node: "mode".into(),
                port: None
            },
            &env
        ))
        .contains("not a `Const`")
    );
    e.apply(C::Undo, &env);
    e.apply(C::Undo, &env);
    assert_eq!(graph(&e).node("k").unwrap().op, Op::Const(Lit::F32(0.5)));
    assert_eq!(graph(&e).properties.len(), 3);
}

#[test]
fn properties_are_added_removed_renamed_and_changed_with_checks() {
    let (mut e, env) = open(GRAPH);
    let tex = new_property("Texture", "albedo", Ty::F32).unwrap();
    assert_eq!(
        e.apply(
            C::AddProperty {
                property: Box::new(tex)
            },
            &env
        ),
        Outcome::Added("albedo".into())
    );
    let dup = new_property("Param", "gain", Ty::F32).unwrap();
    assert!(
        rejected(e.apply(
            C::AddProperty {
                property: Box::new(dup)
            },
            &env
        ))
        .contains("already")
    );
    let bad = new_property("Param", "9x", Ty::F32).unwrap();
    assert!(
        rejected(e.apply(
            C::AddProperty {
                property: Box::new(bad)
            },
            &env
        ))
        .contains("not a valid name")
    );
    // Retype and give a default and a range.
    let mut gain = new_property("Param", "gain", Ty::VEC3).unwrap();
    if let Property::Param { default, ui, .. } = &mut gain {
        *default = Lit::Vec(vec![1.0, 2.0, 3.0]);
        *ui = Some(prism_nodes::Ui::Range(0.0, 10.0));
    }
    e.apply(
        C::SetProperty {
            name: "gain".into(),
            property: Box::new(gain.clone()),
            is_final: true,
        },
        &env,
    );
    assert_eq!(graph(&e).property("gain"), Some(&gain));
    let renamed = new_property("Param", "other", Ty::F32).unwrap();
    assert!(
        rejected(e.apply(
            C::SetProperty {
                name: "gain".into(),
                property: Box::new(renamed),
                is_final: true
            },
            &env
        ))
        .contains("RenameProperty")
    );
    // A rename follows the nodes that read the property.
    e.apply(
        C::AddNode {
            key: "prop:gain".into(),
            at: (0.0, 300.0),
            from: None,
        },
        &env,
    );
    let reader = graph(&e)
        .nodes
        .iter()
        .find(|n| matches!(&n.op, Op::Property(p) if p == "gain"))
        .map(|n| n.id.clone());
    if let Some(id) = reader {
        e.apply(
            C::RenameProperty {
                from: "gain".into(),
                to: "strength".into(),
            },
            &env,
        );
        assert_eq!(
            graph(&e).node(&id).unwrap().op,
            Op::Property("strength".into())
        );
    } else {
        e.apply(
            C::RenameProperty {
                from: "gain".into(),
                to: "strength".into(),
            },
            &env,
        );
    }
    assert!(graph(&e).property("strength").is_some());
    assert!(
        rejected(e.apply(
            C::RenameProperty {
                from: "strength".into(),
                to: "albedo".into()
            },
            &env
        ))
        .contains("already")
    );
    assert!(
        rejected(e.apply(
            C::RemoveProperty {
                name: "nope".into()
            },
            &env
        ))
        .contains("no property")
    );
    e.apply(
        C::RemoveProperty {
            name: "albedo".into(),
        },
        &env,
    );
    assert!(graph(&e).property("albedo").is_none());
    // An enum variant: its values are edited as a list.
    let mut q = new_property("Variant", "quality", Ty::U32).unwrap();
    if let Property::Variant {
        ty,
        values,
        default,
        ..
    } = &mut q
    {
        *ty = Ty::U32;
        *values = vec!["Low".into(), "High".into()];
        *default = Lit::U32(1);
    }
    e.apply(
        C::AddProperty {
            property: Box::new(q),
        },
        &env,
    );
    assert!(e.current().unwrap().applied_seed.is_some());
}

#[test]
fn settings_and_the_name_change_the_graph_and_the_layout() {
    let (mut e, env) = open(GRAPH);
    let seed0 = e.current().unwrap().applied_seed.clone().unwrap();
    let mut settings = graph(&e).settings.clone();
    settings.blend = Blend::Masked(0.4);
    settings.model = Model::Lit;
    settings.double_sided = true;
    settings.features.clearcoat = true;
    e.apply(
        C::SetSettings {
            settings: Box::new(settings.clone()),
            is_final: true,
        },
        &env,
    );
    assert_eq!(graph(&e).settings, settings);
    let text = e.current().unwrap().text.clone();
    assert!(
        text.contains("Masked(0.4)") && text.contains("clearcoat"),
        "{text}"
    );
    let pending = e.current_mut().unwrap().take_pending().unwrap();
    let seed = pending.seed.unwrap();
    assert!(seed.double_sided && seed.features.clearcoat);
    assert_ne!(seed.model as u32, seed0.model as u32);
    // The picker of a shared light graph: `Graph("path")`.
    settings.model = Model::Graph(Some("materials/lights/toon.pgraph".into()));
    e.apply(
        C::SetSettings {
            settings: Box::new(settings),
            is_final: true,
        },
        &env,
    );
    assert!(
        e.current()
            .unwrap()
            .text
            .contains("Graph(\"materials/lights/toon.pgraph\")")
    );
    e.apply(
        C::SetName {
            name: "renamed".into(),
        },
        &env,
    );
    assert_eq!(graph(&e).name, "renamed");
    assert!(
        rejected(e.apply(
            C::SetName {
                name: "bad name".into()
            },
            &env
        ))
        .contains("valid graph name")
    );
    // A slider drag of a setting is one step.
    let d = e.current().unwrap().depth().0;
    for k in 0..5 {
        let mut s = graph(&e).settings.clone();
        s.sort_bias = k as f32;
        e.apply(
            C::SetSettings {
                settings: Box::new(s),
                is_final: k == 4,
            },
            &env,
        );
    }
    assert_eq!(e.current().unwrap().depth().0, d + 1);
}

#[test]
fn copy_cut_paste_and_duplicate_go_through_a_fragment() {
    let (mut e, env) = open(GRAPH);
    e.apply(
        C::Select {
            nodes: vec!["k".into(), "m".into()],
            extend: false,
        },
        &env,
    );
    let Outcome::Copied(text) = e.apply(C::Copy, &env) else {
        panic!("copy gives the text")
    };
    assert_eq!(e.copied.as_deref(), Some(text.as_str()));
    assert!(text.starts_with("Graph("), "{text}");
    // Paste at a position: the pasted `m` reads the pasted `k`.
    let steps = e.current().unwrap().depth().0;
    let Outcome::Pasted(ids) = e.apply(
        C::Paste {
            text: Some(text.clone()),
            at: Some((800.0, 400.0)),
        },
        &env,
    ) else {
        panic!("paste gives the ids")
    };
    assert_eq!(ids.len(), 2);
    assert_eq!(e.current().unwrap().depth().0, steps + 1, "one step");
    assert_eq!(
        e.current().unwrap().selection.nodes.len(),
        2,
        "the pasted nodes are selected"
    );
    let pk = graph(&e).node(&ids[0]).unwrap();
    assert_eq!(pk.at, (800.0, 400.0));
    // Cut removes and copies, as one step.
    e.apply(
        C::Select {
            nodes: ids.clone(),
            extend: false,
        },
        &env,
    );
    let steps = e.current().unwrap().depth().0;
    assert!(matches!(e.apply(C::Cut, &env), Outcome::Copied(_)));
    assert_eq!(e.current().unwrap().depth().0, steps + 1);
    assert!(ids.iter().all(|i| graph(&e).node(i).is_none()));
    // Paste with no text reads the editor's clipboard (the app fills it from the OS's).
    e.clipboard = e.copied.clone().unwrap();
    assert!(matches!(
        e.apply(
            C::Paste {
                text: None,
                at: None
            },
            &env
        ),
        Outcome::Pasted(_)
    ));
    // Duplicate: a copy 24 units down and right, selected.
    e.apply(
        C::Select {
            nodes: vec!["k".into()],
            extend: false,
        },
        &env,
    );
    let Outcome::Pasted(d) = e.apply(C::Duplicate, &env) else {
        panic!("duplicate")
    };
    assert_eq!(graph(&e).node(&d[0]).unwrap().at, (24.0, 24.0));
    // Refusals.
    e.apply(
        C::Select {
            nodes: vec!["out".into()],
            extend: false,
        },
        &env,
    );
    assert!(rejected(e.apply(C::Copy, &env)).contains("nothing to copy"));
    assert!(
        rejected(e.apply(
            C::Paste {
                text: Some("not a graph".into()),
                at: None
            },
            &env
        ))
        .contains("does not hold a graph")
    );
    let outp =
        "Graph(version: 1, kind: Surface, name: \"x\", nodes: [(id: \"o\", op: SurfaceOutput)])";
    assert!(
        rejected(e.apply(
            C::Paste {
                text: Some(outp.into()),
                at: None
            },
            &env
        ))
        .contains("outputs are not pasted")
    );
    e.apply(C::ClearSelection, &env);
    assert!(rejected(e.apply(C::Duplicate, &env)).contains("select nodes"));
}

#[test]
fn groups_comments_and_reroutes_are_editor_state_that_never_recompiles() {
    let (mut e, env) = open(GRAPH);
    let key = e.current().unwrap().key;
    let compiles = e.current().unwrap().compiles;
    e.apply(
        C::Group {
            nodes: vec!["k".into(), "m".into()],
            title: "math".into(),
        },
        &env,
    );
    assert_eq!(graph(&e).groups.len(), 1);
    e.apply(
        C::SetGroup {
            index: 0,
            title: Some("maths".into()),
            color: Some(Some("#5b8def".into())),
        },
        &env,
    );
    assert_eq!(graph(&e).groups[0].title, "maths");
    assert_eq!(graph(&e).groups[0].color.as_deref(), Some("#5b8def"));
    assert!(
        rejected(e.apply(
            C::SetGroup {
                index: 0,
                title: None,
                color: Some(Some("blue".into()))
            },
            &env
        ))
        .contains("not a color")
    );
    assert!(
        rejected(e.apply(
            C::SetGroup {
                index: 3,
                title: None,
                color: None
            },
            &env
        ))
        .contains("no group")
    );
    e.apply(
        C::AddComment {
            at: (10.0, 20.0),
            size: (200.0, 100.0),
            text: "hello".into(),
        },
        &env,
    );
    assert_eq!(e.current().unwrap().selection.comment, Some(0));
    // A resize or a drag is one step.
    let d = e.current().unwrap().depth().0;
    for k in 0..4 {
        e.apply(
            C::SetComment {
                index: 0,
                text: None,
                at: Some((10.0 + k as f32, 20.0)),
                size: Some((200.0 + k as f32, 100.0)),
                is_final: k == 3,
            },
            &env,
        );
    }
    assert_eq!(e.current().unwrap().depth().0, d + 1);
    assert_eq!(graph(&e).comments[0].size, (203.0, 100.0));
    e.apply(
        C::SetComment {
            index: 0,
            text: Some("edited".into()),
            at: None,
            size: Some((1.0, 1.0)),
            is_final: true,
        },
        &env,
    );
    assert_eq!(graph(&e).comments[0].text, "edited");
    assert_eq!(
        graph(&e).comments[0].size,
        (80.0, 40.0),
        "a note keeps a minimum size"
    );
    e.apply(C::SelectGroup { index: Some(0) }, &env);
    assert_eq!(e.current().unwrap().selection.group, Some(0));
    assert_eq!(
        e.current().unwrap().compiles,
        compiles,
        "groups and comments compile nothing"
    );
    assert_eq!(e.current().unwrap().key, key);
    // A reroute is a node: it recompiles, and the wire goes through it.
    let out = e.apply(
        C::InsertReroute {
            to: Target::new("mode", "on"),
            at: (300.0, 0.0),
        },
        &env,
    );
    let Outcome::Added(id) = out else {
        panic!("{out:?}")
    };
    assert_eq!(graph(&e).node(&id).unwrap().op, Op::Reroute);
    assert!(
        e.current().unwrap().ok,
        "{:#?}",
        e.current().unwrap().diagnostics
    );
    assert!(
        rejected(e.apply(
            C::InsertReroute {
                to: Target::new("mode", "off"),
                at: (0.0, 0.0)
            },
            &env
        ))
        .contains("no wire")
    );
    // Deleting a node leaves its group without it; the last member removes the group.
    e.apply(
        C::Delete {
            nodes: vec!["k".into(), "m".into()],
            wires: vec![],
        },
        &env,
    );
    assert!(graph(&e).groups.is_empty());
    e.apply(C::DeleteComment { index: 0 }, &env);
    assert!(graph(&e).comments.is_empty());
    e.apply(C::Ungroup { index: 0 }, &env);
    // Everything is undoable.
    while e.current().unwrap().depth().0 > 0 {
        e.apply(C::Undo, &env);
    }
    assert!(graph(&e).comments.is_empty() && graph(&e).groups.is_empty());
}

const ROUTED: &str = r#"Graph(
    version: 1, kind: Surface, name: "routed",
    settings: (model: Graph),
    nodes: [
        (id: "uv", op: Input("uv"), at: (0, 0)),
        (id: "scaled", op: Mul, in: (a: From("uv"), b: Const(4.0)), at: (100, 0)),
        (id: "mask", op: Swizzle("x"), in: (v: From("scaled")), at: (300, 0)),
        (id: "rad", op: LightInput("radiance"), at: (300, 100)),
        (id: "lit", op: Mul, in: (a: From("rad"), b: From("mask")), at: (400, 0)),
        (id: "lo", op: LightOutput, in: (radiance: From("lit")), at: (500, 0)),
        (id: "out", op: SurfaceOutput, at: (500, 100)),
    ],
)"#;

#[test]
fn route_through_custom_fixes_the_stage_error_and_says_why_when_it_cannot() {
    let (mut e, env) = open(ROUTED);
    let d = e
        .current()
        .unwrap()
        .diagnostics
        .iter()
        .find(|d| d.code == "graph::stage")
        .cloned()
        .expect("a stage error");
    assert_eq!(d.node.as_deref(), Some("uv"));
    assert!(!e.current().unwrap().ok);
    assert_eq!(
        e.apply(C::RouteThroughCustom { node: "uv".into() }, &env),
        Outcome::Done
    );
    let s = e.current().unwrap();
    assert!(s.ok, "{:?}", s.diagnostics);
    assert!(
        s.graph.node("uv_custom").is_some(),
        "the value comes back through `custom`"
    );
    // One step: undo gives the error back.
    e.apply(C::Undo, &env);
    assert!(!e.current().unwrap().ok);
    // What cannot be fixed says why.
    let msg = rejected(e.apply(
        C::RouteThroughCustom {
            node: "nope".into(),
        },
        &env,
    ));
    assert!(msg.contains("no node"), "{msg}");
    e.apply(C::RouteThroughCustom { node: "uv".into() }, &env);
    let msg = rejected(e.apply(C::RouteThroughCustom { node: "uv".into() }, &env));
    assert!(
        msg.contains("custom") || msg.contains("light chain"),
        "{msg}"
    );
}

#[test]
fn save_writes_the_canonical_text_marks_it_saved_and_says_once_that_comments_were_dropped() {
    let hand = "// my stripes\nGraph(\n    version: 1, kind: Surface, name: \"hand\", // trailing\n    nodes: [(id: \"out\", op: SurfaceOutput)],\n)\n";
    assert!(has_comments(hand));
    assert!(
        !has_comments("Graph(name: \"a // b\")"),
        "inside a string is not a comment"
    );
    let env = env();
    let mut e = GraphEditor::default();
    e.open_text("materials/hand.pgraph", hand, &env).unwrap();
    assert!(!e.current().unwrap().dirty(), "just opened from a file");
    assert!(e.current().unwrap().comments_in_file);
    e.apply(
        C::AddOp {
            op: Op::Const(Lit::F32(1.0)),
            label: None,
            at: (0.0, 0.0),
        },
        &env,
    );
    assert!(e.current().unwrap().dirty());
    let mut written: Vec<(String, String)> = Vec::new();
    let saved = e
        .save(None, &env, &mut |p, t| {
            written.push((p.into(), t.into()));
            Ok(())
        })
        .unwrap();
    assert!(saved.dropped_comments);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, "materials/hand.pgraph");
    assert!(!written[0].1.contains("//"), "canonical: {}", written[0].1);
    assert_eq!(
        parse(&written[0].1).unwrap(),
        graph(&e).clone(),
        "reads back to the same graph"
    );
    assert!(!e.current().unwrap().dirty());
    let notice = e.current().unwrap().notice.clone().unwrap();
    assert!(
        notice.contains("comments") && notice.contains("dropped"),
        "{notice}"
    );
    // Saving again: no more notice about comments.
    let again = e.save(None, &env, &mut |_, _| Ok(())).unwrap();
    assert!(!again.dropped_comments);
    assert!(
        !e.current()
            .unwrap()
            .notice
            .clone()
            .unwrap()
            .contains("dropped")
    );
    // A failed write leaves the graph dirty.
    e.apply(C::SetName { name: "x2".into() }, &env);
    let err = e
        .save(None, &env, &mut |_, _| Err("disk full".into()))
        .unwrap_err();
    assert!(err.contains("disk full"));
    assert!(e.current().unwrap().dirty());
    // Save as: a new session under the new path, shown; the old one stays.
    let saved = e
        .save(Some("materials/copy.pgraph"), &env, &mut |_, _| Ok(()))
        .unwrap();
    assert_eq!(saved.path, "materials/copy.pgraph");
    assert_eq!(e.current().unwrap().path, "materials/copy.pgraph");
    assert!(!e.current().unwrap().dirty());
    assert!(
        e.session("materials/hand.pgraph").unwrap().dirty(),
        "the original was not saved"
    );
    // A graph made in the editor has no file until it is saved.
    e.apply(
        C::New {
            path: "materials/fresh.pgraph".into(),
        },
        &env,
    );
    assert!(e.current().unwrap().dirty(), "no file yet");
    assert!(graph(&e).node("out").is_some());
    assert_eq!(graph(&e).name, "fresh");
    e.save(None, &env, &mut |_, _| Ok(())).unwrap();
    assert!(!e.current().unwrap().dirty());
}

#[test]
fn a_hand_written_light_module_is_in_the_editors_store() {
    const G: &str = r#"Graph(
        version: 1, kind: Surface, name: "toonish",
        settings: (model: Custom, light: Wesl("materials/toon_light.wesl")),
        nodes: [(id: "out", op: SurfaceOutput, in: (base_color: Const((0.5, 0.5, 0.5))))],
    )"#;
    let wesl = "fn light(l: LightInput, s: Surface) -> vec3<f32> { return vec3<f32>(1.0); }";
    let (e, _) = open(G);
    let missing = e
        .current()
        .unwrap()
        .diagnostics
        .iter()
        .any(|d| d.is_error());
    assert!(missing, "without the module the store cannot resolve it");
    let mut env = env();
    env.light_modules.insert(
        "materials/toon_light.wesl".into(),
        light_module("materials/toon_light.wesl", wesl).unwrap(),
    );
    let mut e = GraphEditor::default();
    e.apply(
        C::OpenGraph {
            path: "materials/toonish.pgraph".into(),
            graph: Box::new(parse(G).unwrap()),
        },
        &env,
    );
    let s = e.current().unwrap();
    assert!(s.ok, "with the module: {:?}", s.diagnostics);
    assert!(s.text.contains("Custom"));
}

// -- Controls, Problems and the Code view as data ----------------------------------------------

use bevy::math::Vec4;
use bevy::prelude::LinearRgba;
use prism_inspector_core::graph::{
    ControlKind, ControlTarget, ControlValue, Fix, PgraphIndex, ProblemSource, code_view,
    control_command, counts, merged_with, node_controls, problems,
};

#[test]
fn a_node_has_the_controls_its_op_and_inputs_call_for_and_each_edit_is_a_command() {
    let (e, env) = open(GRAPH);
    let s = e.current().unwrap();
    let ins = |id: &str| s.inputs(id, &env);
    // A float constant.
    let c = node_controls(s, "k", &ins("k"));
    assert_eq!(c[0].target, ControlTarget::Const { node: "k".into() });
    assert!(matches!(c[0].kind, ControlKind::Number { value, int: false, .. } if value == 0.5));
    let cmd = control_command(
        s,
        &c[0].target,
        &ins("k"),
        ControlValue::Number(0.75),
        false,
    )
    .unwrap();
    assert_eq!(
        cmd,
        C::SetConst {
            node: "k".into(),
            port: None,
            value: Lit::F32(0.75),
            is_final: false
        }
    );
    // A color constant, with its label control and then the mute switch last.
    let c = node_controls(s, "c", &ins("c"));
    assert!(matches!(c[0].kind, ControlKind::Color { .. }));
    assert_eq!(
        c.last().unwrap().target,
        ControlTarget::Mute { node: "c".into() }
    );
    let label = c.iter().rev().nth(1).unwrap();
    assert_eq!(label.target, ControlTarget::Label { node: "c".into() });
    assert_eq!(
        label.kind,
        ControlKind::Text {
            value: "tint".into()
        }
    );
    let cmd = control_command(
        s,
        &c[0].target,
        &ins("c"),
        ControlValue::Color(LinearRgba::new(1.0, 0.0, 0.5, 1.0)),
        true,
    )
    .unwrap();
    assert!(matches!(cmd, C::SetConst { value: Lit::Rgba(v), .. } if v == [1.0, 0.0, 0.5, 1.0]));
    // A mismatched value is not a command.
    assert!(control_command(s, &c[0].target, &ins("c"), ControlValue::Number(1.0), true).is_none());
    // The inline constant of an unconnected input (`b: Const(2.0)`), and the default of one that
    // has none, dimmed.
    let c = node_controls(s, "m", &ins("m"));
    let b = c.iter().find(|x| x.label == "b").expect("b has a control");
    assert!(!b.dimmed);
    assert_eq!(
        b.target,
        ControlTarget::Input {
            node: "m".into(),
            port: "b".into()
        }
    );
    assert!(c.iter().all(|x| x.label != "a"), "`a` is wired: no control");
    // Mask and condition are text; a switch condition and a property are choices.
    let c = node_controls(s, "sw", &ins("sw"));
    assert_eq!(c[0].kind, ControlKind::Text { value: "xy".into() });
    let cmd = control_command(
        s,
        &c[0].target,
        &ins("sw"),
        ControlValue::Text(" rg ".into()),
        true,
    )
    .unwrap();
    assert_eq!(
        cmd,
        C::SetOp {
            node: "sw".into(),
            op: Op::Swizzle("rg".into())
        }
    );
    let c = node_controls(s, "mode", &ins("mode"));
    assert_eq!(
        c[0].kind,
        ControlKind::Text {
            value: "FAST".into()
        }
    );
    // A `Property` node chooses among the properties.
    let mut e2 = e;
    e2.apply(
        C::AddNode {
            key: "prop:gain".into(),
            at: (0.0, 300.0),
            from: None,
        },
        &env,
    );
    let s2 = e2.current().unwrap();
    let pid = s2
        .graph
        .nodes
        .iter()
        .find(|n| matches!(n.op, Op::Property(_)))
        .unwrap()
        .id
        .clone();
    let c = node_controls(s2, &pid, &s2.inputs(&pid, &env));
    let ControlKind::Choice { options, selected } = &c[0].kind else {
        panic!("{:?}", c[0].kind)
    };
    assert_eq!(options, &["gain", "fast", "slow"]);
    assert_eq!(*selected, Some(0));
    let cmd = control_command(s2, &c[0].target, &[], ControlValue::Choice(1), true).unwrap();
    assert_eq!(
        cmd,
        C::SetOp {
            node: pid,
            op: Op::Property("fast".into())
        }
    );
}

#[test]
fn integer_and_vector_constants_keep_their_type_when_edited() {
    let g = r#"Graph(version: 1, kind: Surface, name: "t", nodes: [
        (id: "i", op: Const(I32(3))), (id: "u", op: Const(U32(2))),
        (id: "v", op: Const((1.0, 2.0, 3.0))), (id: "b", op: Const(true)),
    ])"#;
    let (e, env) = open(g);
    let s = e.current().unwrap();
    let go = |id: &str, v: ControlValue| {
        let c = node_controls(s, id, &s.inputs(id, &env));
        control_command(s, &c[0].target, &[], v, true).unwrap()
    };
    assert!(matches!(
        go("i", ControlValue::Number(4.6)),
        C::SetConst {
            value: Lit::I32(5),
            ..
        }
    ));
    assert!(matches!(
        go("u", ControlValue::Number(-3.0)),
        C::SetConst {
            value: Lit::U32(0),
            ..
        }
    ));
    let C::SetConst {
        value: Lit::Vec(v), ..
    } = go("v", ControlValue::Vec(Vec4::new(9.0, 8.0, 7.0, 6.0)))
    else {
        panic!("a vector")
    };
    assert_eq!(v, [9.0, 8.0, 7.0], "a vec3 stays a vec3");
    assert!(matches!(
        go("b", ControlValue::Bool(false)),
        C::SetConst {
            value: Lit::Bool(false),
            ..
        }
    ));
}

#[test]
fn problems_list_the_graph_its_dependencies_and_the_library_and_offer_the_fix() {
    // A graph with a stage error: the entry carries the fix.
    let (e, env) = open(ROUTED);
    let index = PgraphIndex::default();
    let list = problems(&e, &index, None, None);
    let stage = list
        .iter()
        .find(|p| p.code == "graph::stage")
        .expect("a stage problem");
    assert_eq!(stage.node.as_deref(), Some("uv"));
    assert_eq!(stage.file, "materials/tools.pgraph");
    assert_eq!(stage.source, ProblemSource::Graph);
    assert!(stage.line > 0, "it points at the node's line");
    assert_eq!(
        stage.fix,
        Some(Fix::RouteThroughCustom { node: "uv".into() })
    );
    assert!(stage.is_in("materials/tools.pgraph"));
    assert_eq!(counts(&list).0, 1);
    // Applying the fix empties the list.
    let mut e = e;
    e.apply(C::RouteThroughCustom { node: "uv".into() }, &env);
    assert!(
        problems(&e, &index, None, None)
            .iter()
            .all(|p| !p.is_error())
    );

    // A type error: the node and the port.
    let bad = r#"Graph(version: 1, kind: Surface, name: "bad", nodes: [
        (id: "t", op: Const(Rgba(1.0, 0.0, 0.0, 1.0))),
        (id: "m", op: Mul, in: (a: From("t"), b: Const(2.0))),
        (id: "out", op: SurfaceOutput, in: (roughness: From("t"))),
    ])"#;
    let (e, _) = open(bad);
    let list = problems(&e, &index, None, None);
    let p = list
        .iter()
        .find(|p| p.code == "graph::type")
        .expect("a type problem");
    assert_eq!(
        (p.node.as_deref(), p.port.as_deref()),
        (Some("out"), Some("roughness"))
    );
    assert!(p.fix.is_none());
}

#[test]
fn a_problem_in_a_subgraph_is_listed_under_its_own_file() {
    const USES: &str = r#"Graph(version: 1, kind: Surface, name: "u", nodes: [
        (id: "d", op: Subgraph("materials/lib/broken.pgraph"), in: (x: Const(1.0))),
        (id: "out", op: SurfaceOutput, in: (roughness: From("d"))),
    ])"#;
    const BROKEN: &str = r#"Graph(version: 1, kind: Subgraph(inputs: [(name: "x", ty: F32)], outputs: [(name: "y", ty: F32)]),
        contract: "subgraph@1", name: "broken", nodes: [
        (id: "i", op: SubInput("x")),
        (id: "bad", op: Property("nope")),
        (id: "o", op: SubOutput("y"), in: (v: From("bad"))),
    ])"#;
    let mut env = env();
    let broken = std::sync::Arc::new(parse(BROKEN).unwrap());
    env.files
        .insert("materials/lib/broken.pgraph".into(), broken.clone());
    let mut e = GraphEditor::default();
    e.apply(
        C::OpenGraph {
            path: "materials/u.pgraph".into(),
            graph: Box::new(parse(USES).unwrap()),
        },
        &env,
    );
    let list = problems(&e, &PgraphIndex::default(), None, None);
    let in_dep: Vec<_> = list
        .iter()
        .filter(|p| p.file == "materials/lib/broken.pgraph")
        .collect();
    assert!(
        !in_dep.is_empty(),
        "the subgraph's problem names its file: {:#?}",
        list.iter()
            .map(|p| (&p.file, &p.code, &p.message))
            .collect::<Vec<_>>()
    );
    assert!(in_dep.iter().all(|p| p.source == ProblemSource::Dependency));
    assert!(
        in_dep
            .iter()
            .any(|p| p.node.as_deref() == Some("bad") && p.line > 0),
        "{in_dep:#?}"
    );
    assert!(
        !in_dep[0].is_in("materials/u.pgraph"),
        "it is not a node of the open graph"
    );
}

#[test]
fn library_problems_are_in_the_list_with_the_file_and_line_to_open() {
    let lib = NodeLibrary::with_builtin();
    let _ = lib.scan_module(
        "package::shaders::nodes::broken",
        "fn f(h: f32 -> f32 {",
        None,
    );
    let (e, _) = open(GRAPH);
    let list = problems(&e, &PgraphIndex::default(), None, Some(&lib));
    let p = list
        .iter()
        .find(|p| p.source == ProblemSource::Library && p.is_error())
        .expect("the broken module is a problem");
    assert_eq!(p.file, "shaders/nodes/broken.wesl");
    assert!(p.line >= 1);
    assert!(p.help.as_deref().unwrap().contains("last good nodes"));
}

#[test]
fn the_code_view_marks_the_selected_nodes_lines_and_the_ones_merged_with_them() {
    // Two identical `Mul`s are one expression to the compiler: selecting either marks both.
    let g = r#"Graph(version: 1, kind: Surface, name: "cse",
        properties: [Param(name: "gain", ty: F32, default: 1.0)],
        nodes: [
        (id: "g", op: Property("gain")),
        (id: "a", op: Mul, in: (a: From("g"), b: Const(2.0)), label: "twice"),
        (id: "b", op: Mul, in: (a: From("g"), b: Const(2.0))),
        (id: "s", op: Add, in: (a: From("a"), b: From("b"))),
        (id: "out", op: SurfaceOutput, in: (roughness: From("s"))),
    ])"#;
    let (mut e, env) = open(g);
    assert!(
        e.current().unwrap().ok,
        "{:?}",
        e.current().unwrap().diagnostics
    );
    let mut merged = merged_with(&e.current().unwrap().graph, "b");
    merged.sort();
    assert_eq!(merged, ["a", "b"]);
    e.apply(
        C::Select {
            nodes: vec!["b".into()],
            extend: false,
        },
        &env,
    );
    let view = code_view(e.current().unwrap(), None);
    assert!(!view.stale);
    assert!(view.marked.contains("a") && view.marked.contains("b"));
    let hl: Vec<&str> = view
        .lines
        .iter()
        .filter(|l| l.highlighted)
        .map(|l| l.text.as_str())
        .collect();
    assert!(
        !hl.is_empty(),
        "something is highlighted: {:#?}",
        view.lines
    );
    assert!(
        hl.iter().any(|l| l.contains("twice")),
        "the representative's line: {hl:?}"
    );
    assert!(view.first_highlight().is_some());
    // Nothing selected: nothing highlighted.
    e.apply(C::ClearSelection, &env);
    assert!(
        code_view(e.current().unwrap(), None)
            .lines
            .iter()
            .all(|l| !l.highlighted)
    );
    // A graph with an error shows the last good version, marked stale.
    e.apply(
        C::Delete {
            nodes: vec!["g".into()],
            wires: vec![],
        },
        &env,
    );
    let _ = e.apply(
        C::SetOp {
            node: "s".into(),
            op: Op::Add,
        },
        &env,
    );
    e.apply(
        C::Connect {
            from: prism_inspector_core::graph::Source::new("s", "out"),
            to: Target::new("s", "a"),
        },
        &env,
    );
    let view = code_view(e.current().unwrap(), None);
    assert!(view.stale || e.current().unwrap().ok);
}

// -- Editing a property or the settings, as functions ------------------------------------------

use prism_inspector_core::graph::{
    PropertyPart, SettingsPart, default_control, edit_property, edit_settings, model_index,
};

#[test]
fn a_property_is_edited_part_by_part_and_a_bad_value_is_refused() {
    let p = new_property("Param", "gain", Ty::F32).unwrap();
    // The default, as a control and back.
    assert!(matches!(default_control(&p), Some(ControlKind::Number { value, .. }) if value == 0.0));
    let q = edit_property(&p, PropertyPart::Default, ControlValue::Number(2.5)).unwrap();
    assert!(matches!(&q, Property::Param { default: Lit::F32(x), .. } if *x == 2.5));
    // The range: the end that moves drags the other one along when they would cross.
    let q = edit_property(&q, PropertyPart::Max, ControlValue::Number(4.0)).unwrap();
    let q = edit_property(&q, PropertyPart::Min, ControlValue::Number(-1.0)).unwrap();
    assert!(
        matches!(&q, Property::Param { ui: Some(prism_nodes::Ui::Range(a, b)), .. } if (*a, *b) == (-1.0, 4.0))
    );
    let q2 = edit_property(&q, PropertyPart::Min, ControlValue::Number(9.0)).unwrap();
    assert!(
        matches!(&q2, Property::Param { ui: Some(prism_nodes::Ui::Range(a, b)), .. } if (*a, *b) == (9.0, 9.0))
    );
    // Retyping resets the default and drops the range; the same type changes nothing.
    let v3 = edit_property(&q, PropertyPart::Type, ControlValue::Choice(2)).unwrap();
    assert!(
        matches!(&v3, Property::Param { ty, default: Lit::Vec(v), ui: None, .. } if *ty == Ty::VEC3 && v.len() == 3)
    );
    assert_eq!(
        edit_property(&q, PropertyPart::Type, ControlValue::Choice(0)).unwrap(),
        q
    );
    assert!(edit_property(&q, PropertyPart::Type, ControlValue::Choice(99)).is_none());
    // A vector default keeps its width; a number for a vector is refused.
    let v = edit_property(
        &v3,
        PropertyPart::Default,
        ControlValue::Vec(Vec4::new(1.0, 2.0, 3.0, 4.0)),
    )
    .unwrap();
    assert!(matches!(&v, Property::Param { default: Lit::Vec(d), .. } if *d == [1.0, 2.0, 3.0]));
    assert!(edit_property(&v3, PropertyPart::Default, ControlValue::Number(1.0)).is_none());
    // A range only belongs to a float.
    assert!(edit_property(&v3, PropertyPart::Min, ControlValue::Number(0.0)).is_none());
    // A texture: dimension and optional.
    let t = new_property("Texture", "albedo", Ty::F32).unwrap();
    let t = edit_property(&t, PropertyPart::Dim, ControlValue::Choice(2)).unwrap();
    assert!(matches!(&t, Property::Texture { dim, .. } if *dim == prism_nodes::Dim::Cube));
    let t = edit_property(&t, PropertyPart::Optional, ControlValue::Bool(true)).unwrap();
    assert!(matches!(&t, Property::Texture { optional: true, .. }));
    // A variant becomes an enum from a list of names; its default is an index.
    let var = new_property("Variant", "quality", Ty::BOOL).unwrap();
    let e = edit_property(
        &var,
        PropertyPart::Values,
        ControlValue::Text("Low, Medium ,High".into()),
    )
    .unwrap();
    assert!(
        matches!(&e, Property::Variant { values, ty, default: Lit::U32(0), .. } if values == &["Low", "Medium", "High"] && *ty == Ty::U32)
    );
    assert!(matches!(
        default_control(&e),
        Some(ControlKind::Choice {
            selected: Some(0),
            ..
        })
    ));
    let e = edit_property(&e, PropertyPart::Default, ControlValue::Choice(2)).unwrap();
    assert!(matches!(
        &e,
        Property::Variant {
            default: Lit::U32(2),
            ..
        }
    ));
    // Shrinking the list keeps the default in range; repeats and bad names are refused.
    let e = edit_property(
        &e,
        PropertyPart::Values,
        ControlValue::Text("Low, High".into()),
    )
    .unwrap();
    assert!(matches!(
        &e,
        Property::Variant {
            default: Lit::U32(0),
            ..
        }
    ));
    assert!(edit_property(&e, PropertyPart::Values, ControlValue::Text("A, A".into())).is_none());
    assert!(edit_property(&e, PropertyPart::Values, ControlValue::Text("9x".into())).is_none());
    let plain = edit_property(&e, PropertyPart::Values, ControlValue::Text("".into())).unwrap();
    assert!(
        matches!(&plain, Property::Variant { values, ty, .. } if values.is_empty() && *ty == Ty::BOOL)
    );
    // An instance value has a type and a default.
    let i = new_property("Instance", "wet", Ty::F32).unwrap();
    let i = edit_property(&i, PropertyPart::Default, ControlValue::Number(0.3)).unwrap();
    assert!(matches!(&i, Property::Instance { default: Lit::F32(x), .. } if *x == 0.3));
}

#[test]
fn settings_are_edited_field_by_field_with_the_light_graph_picker() {
    let (e, _) = open(GRAPH);
    let s = e.current().unwrap().graph.settings.clone();
    assert_eq!(model_index(&s.model), 1, "Unlit");
    let lights = vec![
        "materials/lights/toon.pgraph".to_string(),
        "materials/lights/rim.pgraph".to_string(),
    ];
    let mods = vec!["materials/toon_light.wesl".to_string()];
    let ed = |s: &prism_nodes::Settings, p: SettingsPart, v: ControlValue| {
        edit_settings(s, p, v, &lights, &mods)
    };
    // The model, then the light graph picker only means something for `Graph`.
    let g = ed(&s, SettingsPart::Model, ControlValue::Choice(6)).unwrap();
    assert_eq!(g.model, Model::Graph(None));
    let g = ed(&g, SettingsPart::LightGraph, ControlValue::Choice(2)).unwrap();
    assert_eq!(
        g.model,
        Model::Graph(Some("materials/lights/rim.pgraph".into()))
    );
    // Choosing the model `Graph` again keeps the path; `0` is "this graph's own chains".
    assert_eq!(
        ed(&g, SettingsPart::Model, ControlValue::Choice(6))
            .unwrap()
            .model,
        g.model
    );
    assert_eq!(
        ed(&g, SettingsPart::LightGraph, ControlValue::Choice(0))
            .unwrap()
            .model,
        Model::Graph(None)
    );
    assert!(ed(&g, SettingsPart::LightGraph, ControlValue::Choice(9)).is_none());
    // A hand-written light module makes the model `Custom`.
    let c = ed(&s, SettingsPart::LightModule, ControlValue::Choice(1)).unwrap();
    assert_eq!(c.model, Model::Custom);
    assert_eq!(
        c.light,
        Some(prism_nodes::LightRef::Wesl(
            "materials/toon_light.wesl".into()
        ))
    );
    // Blend keeps the cutoff of `Masked` and only edits it while masked.
    assert!(ed(&s, SettingsPart::Cutoff, ControlValue::Number(0.3)).is_none());
    let m = ed(&s, SettingsPart::Blend, ControlValue::Choice(1)).unwrap();
    assert_eq!(m.blend, Blend::Masked(0.5));
    let m = ed(&m, SettingsPart::Cutoff, ControlValue::Number(0.25)).unwrap();
    assert_eq!(m.blend, Blend::Masked(0.25));
    assert_eq!(
        ed(&m, SettingsPart::Blend, ControlValue::Choice(1))
            .unwrap()
            .blend,
        Blend::Masked(0.25)
    );
    // Flags, features, the root keys.
    let f = ed(&s, SettingsPart::DoubleSided, ControlValue::Bool(true)).unwrap();
    let f = ed(
        &f,
        SettingsPart::Feature("clearcoat"),
        ControlValue::Bool(true),
    )
    .unwrap();
    let f = ed(&f, SettingsPart::DepthWrite, ControlValue::Bool(false)).unwrap();
    let f = ed(&f, SettingsPart::RenderMethod, ControlValue::Choice(2)).unwrap();
    let f = ed(&f, SettingsPart::SortBias, ControlValue::Number(3.0)).unwrap();
    assert!(f.double_sided && f.features.clearcoat && !f.depth_write && f.sort_bias == 3.0);
    assert_eq!(f.render_method, prism_nodes::RenderMethod::Deferred);
    assert!(ed(&f, SettingsPart::Feature("nope"), ControlValue::Bool(true)).is_none());
    assert!(
        ed(&f, SettingsPart::Fog, ControlValue::Number(1.0)).is_none(),
        "a number is not a flag"
    );
    assert!(ed(&f, SettingsPart::SortBias, ControlValue::Number(f32::NAN)).is_none());
}

/// **Convert to code** writes the WESL and the Rust snippet next to the graph, for a graph with
/// a feature the snippet has to carry; the files are what `prism_nodes::export` makes of the graph.
#[test]
fn convert_to_code_writes_both_files_next_to_the_graph() {
    let (mut e, env) = open(GRAPH);
    let dirty = e.current().unwrap().dirty();
    let mut written: Vec<(String, String)> = Vec::new();
    let done = e
        .export(Some("tools_code"), &env, &mut |p, t| {
            written.push((p.to_string(), t.to_string()));
            Ok(())
        })
        .expect("exports");
    let names: Vec<&str> = written.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        names,
        ["materials/tools_code.wesl", "materials/tools_code.rs"]
    );
    assert!(
        written[0]
            .1
            .starts_with("// Exported from materials/tools.pgraph.")
    );
    assert!(written[0].1.contains("prism_generated::tools_code"));
    assert!(
        written[1].1.contains("struct ToolsCode {"),
        "{}",
        written[1].1
    );
    assert!(written[1].1.contains("model = Unlit"), "{}", written[1].1);
    assert!(written[1].1.contains("#[param(range = 0.0..=4.0)]"));
    assert_eq!(done.files.len(), 2);
    let notice = e.current().unwrap().notice.clone().unwrap();
    assert!(notice.contains("Converted to code"), "{notice}");
    // The graph itself is untouched: converting is not saving.
    assert_eq!(e.current().unwrap().dirty(), dirty);
}

/// A graph with an error exports nothing and says why on the Save line.
#[test]
fn convert_to_code_of_a_broken_graph_writes_nothing() {
    let (mut e, env) = open(
        r#"Graph(version: 1, kind: Surface, name: "broken", nodes: [
            (id: "t", op: Property("missing")),
            (id: "out", op: SurfaceOutput, in: (roughness: From("t"))),
        ])"#,
    );
    let mut n = 0;
    let err = e
        .export(None, &env, &mut |_, _| {
            n += 1;
            Ok(())
        })
        .unwrap_err();
    assert_eq!(n, 0);
    assert!(err.contains("missing"), "{err}");
    assert!(
        e.current()
            .unwrap()
            .notice
            .clone()
            .unwrap()
            .contains("failed")
    );
}

/// **Publish as node** writes a subgraph under a library root, and refuses anything else.
#[test]
fn publish_as_node_writes_a_subgraph_and_refuses_a_material() {
    let (mut e, env) = open(
        r#"Graph(version: 1, kind: Subgraph(inputs: [(name: "x", ty: F32)], outputs: [(name: "y", ty: F32)]),
            name: "double", nodes: [
            (id: "i", op: SubInput("x")),
            (id: "m", op: Mul, in: (a: From("i"), b: Const(2.0))),
            (id: "o", op: SubOutput("y"), in: (v: From("m"))),
        ])"#,
    );
    let mut written: Vec<(String, String)> = Vec::new();
    e.publish(None, &env, &mut |p, t| {
        written.push((p.to_string(), t.to_string()));
        Ok(())
    })
    .expect("publishes");
    assert_eq!(written[0].0, "nodes/double.wesl");
    assert!(
        written[0]
            .1
            .contains("/// @node(category = \"Subgraphs\", name = \"Double\")")
    );
    assert!(written[0].1.contains("/// @out(y)"));
    assert!(written[0].1.contains("fn double(x: f32) -> f32 {"));

    let (mut e, env) = open(GRAPH);
    let err = e.publish(None, &env, &mut |_, _| Ok(())).unwrap_err();
    assert!(err.contains("only a `Subgraph`"), "{err}");
}

/// prism-c9z.43: a bump normal (world space) into the tangent-space `normal` port is a warning
/// in the Problems list with a one-click fix, which sets `settings.normal_space` and clears it.
#[test]
fn the_world_normal_warning_has_a_one_click_fix() {
    use prism_inspector_core::graph::{Fix, PgraphIndex, problems};
    let (mut e, env) = open(
        r#"Graph(version: 1, kind: Surface, name: "bump",
            properties: [Param(name: "h", ty: F32, default: 0.5)],
            nodes: [
              (id: "h", op: Property("h")),
              (id: "pos", op: Input("world_position")),
              (id: "nrm", op: Input("world_normal")),
              (id: "bump", op: Call("bevy_prism::uv::normal_from_height"), in: (h: From("h"), p: From("pos"), n: From("nrm"))),
              (id: "out", op: SurfaceOutput, in: (normal: From("bump"))),
            ])"#,
    );
    let index = PgraphIndex::default();
    let list = problems(&e, &index, None, None);
    let p = list
        .iter()
        .find(|p| p.message.contains("tangent-space"))
        .unwrap_or_else(|| panic!("{list:?}"));
    assert_eq!(p.fix, Some(Fix::SetNormalSpaceWorld));
    assert!(!p.is_error());
    e.apply(
        C::SetNormalSpace {
            space: prism_nodes::NormalSpace::World,
        },
        &env,
    );
    assert!(
        problems(&e, &index, None, None)
            .iter()
            .all(|p| !p.message.contains("tangent-space"))
    );
    // One undo step, back to the warning.
    e.apply(C::Undo, &env);
    assert!(
        problems(&e, &index, None, None)
            .iter()
            .any(|p| p.message.contains("tangent-space"))
    );
}

/// prism-c9z.68: what a file holds of the thumbnails is read once, and written back with the graph.
#[test]
fn thumbnail_choices_are_read_from_the_file_and_written_back() {
    use bevy::math::Vec2;
    use prism_inspector_core::graph::{GraphPreviews, ThumbShape, ThumbSize};
    let text = r#"Graph(version: 1, kind: Surface, name: "looks", nodes: [
        (id: "a", op: Const(0.5), look: (eye: false), at: (0, 0)),
        (id: "b", op: Mul, in: (a: From("a"), b: Const(2.0)), look: (eye: true, size: Large, shape: Sphere), at: (200, 0)),
        (id: "c", op: Add, in: (a: From("b"), b: Const(1.0)), at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("c")), at: (600, 0)),
    ], preview: (light: (30.0, 45.0), size: Large))"#;
    let g = parse(text).unwrap();
    let mut p = GraphPreviews::default();
    p.import_looks("materials/looks.pgraph", &g);
    assert_eq!(p.opts("materials/looks.pgraph", "a").visible, Some(false));
    let b = p.opts("materials/looks.pgraph", "b");
    assert_eq!(
        (b.visible, b.size, b.shape),
        (Some(true), Some(ThumbSize::Large), Some(ThumbShape::Sphere))
    );
    assert_eq!(p.opts("materials/looks.pgraph", "c"), Default::default());
    assert_eq!(p.light, Vec2::new(30.0, 45.0));
    assert_eq!(p.default_size, ThumbSize::Large);
    // Writing them into a graph that has none gives the file's choices back, and a node with no
    // choice of its own has no `look`.
    let mut copy = parse(
        &text
            .replace(", look: (eye: false)", "")
            .replace(", look: (eye: true, size: Large, shape: Sphere)", "")
            .replace(", preview: (light: (30.0, 45.0), size: Large)", ""),
    )
    .unwrap();
    assert!(copy.nodes.iter().all(|n| n.look.is_none()) && copy.preview.is_none());
    p.export_looks("materials/looks.pgraph", &mut copy);
    assert_eq!(prism_nodes::write(&copy), prism_nodes::write(&g));
    // A graph whose file was never read here is left alone.
    let mut other = g.clone();
    other.nodes[0].look = None;
    p.export_looks("materials/other.pgraph", &mut other);
    assert!(other.nodes[0].look.is_none());
    // Reading twice does not undo what was chosen since.
    p.import_looks(
        "materials/looks.pgraph",
        &parse(&text.replace("eye: false", "eye: true")).unwrap(),
    );
    assert_eq!(p.opts("materials/looks.pgraph", "a").visible, Some(false));
}

/// The acceptance graph (71 nodes and a subgraph) opens in the editor with no error when its
/// subgraph is in the store, and without it the error names the file.
#[test]
fn the_rock_graph_opens_in_the_editor() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bevy_prism/assets");
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let mut env = env();
    let wet = parse(&read("materials/lib/wet_grade.pgraph")).unwrap();
    env.files.insert(
        "materials/lib/wet_grade.pgraph".into(),
        std::sync::Arc::new(wet),
    );
    let mut e = GraphEditor::default();
    e.open_text(
        "materials/rock_graph.pgraph",
        &read("materials/rock_graph.pgraph"),
        &env,
    )
    .unwrap();
    let s = e.current().unwrap();
    let errors: Vec<_> = s.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(s.ok && s.graph.nodes.len() == 71);

    // Opening it while another graph (one that names no subgraph) is the open one: the environment
    // is the opened graph's, from the index (it was the open graph's, and the open failed with
    // `graph::subgraph`).
    use prism_inspector_core::graph::{PgraphFile, PgraphIndex, env_for};
    let mut index = PgraphIndex::default();
    index.files.push(PgraphFile {
        path: "materials/lib/wet_grade.pgraph".into(),
        graph: Some(std::sync::Arc::new(
            parse(&read("materials/lib/wet_grade.pgraph")).unwrap(),
        )),
        error: None,
    });
    let (mut e, plain) = open(GRAPH);
    let rock = parse(&read("materials/rock_graph.pgraph")).unwrap();
    let lib = NodeLibrary::with_builtin();
    let wrong = prism_inspector_core::graph::edit_env(&e, &index, Some(&lib));
    assert!(
        !wrong.files.contains_key("materials/lib/wet_grade.pgraph"),
        "the open graph names none"
    );
    let right = env_for(&e, &index, Some(&lib), "materials/rock_graph.pgraph", &rock);
    assert!(right.files.contains_key("materials/lib/wet_grade.pgraph"));
    e.open_text(
        "materials/rock_graph.pgraph",
        &read("materials/rock_graph.pgraph"),
        &right,
    )
    .unwrap();
    assert!(
        e.current().unwrap().ok,
        "{:?}",
        e.current().unwrap().diagnostics
    );
    let _ = plain;
}

/// `UndoTo` goes to any step of the history in **one** command (one compile, one revision): the
/// History tab's jump, prism-az1.71. And the count of steps ever recorded moves at the 100-step
/// limit, where the depth does not (the Delete toast watches it).
#[test]
fn undo_to_jumps_to_a_step_in_one_command_and_steps_recorded_moves_at_the_limit() {
    let (mut e, env) = open(GRAPH);
    for i in 1..=5 {
        e.apply(
            C::Move {
                nodes: vec![("k".into(), (10.0 * i as f32, 0.0))],
                is_final: true,
            },
            &env,
        );
    }
    let s = e.current().unwrap();
    assert_eq!(s.depth(), (5, 0));
    assert_eq!(s.steps_recorded(), 5);
    let (revision, compiles) = (s.revision, s.compiles);
    // Back to step 2 in one command.
    let o = e.apply(C::UndoTo { applied: 2 }, &env);
    assert!(matches!(o, Outcome::Done), "{o:?}");
    let s = e.current().unwrap();
    assert_eq!(s.depth(), (2, 3));
    assert_eq!(s.graph.node("k").unwrap().at, (20.0, 0.0));
    assert_eq!(s.revision, revision + 1, "one revision for the whole jump");
    assert_eq!(s.compiles, compiles + 1, "one compile");
    // Forward to the end, and past it (clamped).
    e.apply(C::UndoTo { applied: 99 }, &env);
    let s = e.current().unwrap();
    assert_eq!(s.depth(), (5, 0));
    assert_eq!(s.graph.node("k").unwrap().at, (50.0, 0.0));
    // The history view and the command agree on the position.
    assert_eq!(e.history_view("materials/tools.pgraph").applied, 5);
    // At the limit the depth stops at 100 and the count of steps goes on.
    for i in 0..110 {
        e.apply(
            C::Move {
                nodes: vec![("k".into(), (100.0 + i as f32, 0.0))],
                is_final: true,
            },
            &env,
        );
    }
    let s = e.current().unwrap();
    assert_eq!(s.depth().0, 100, "the limit");
    assert_eq!(s.steps_recorded(), 115, "but every step was counted");
}

/// `Compiled::animated` reaches the session: the nodes downstream of `Time` (M3).
#[test]
fn a_session_knows_which_nodes_are_animated() {
    let (e, _) = open(
        r#"Graph(
        version: 1, kind: Surface, name: "anim", settings: (model: Unlit), properties: [],
        nodes: [
            (id: "t", op: Time, at: (0, 0)),
            (id: "m", op: Mul, in: (a: From("t"), b: Const(2.0)), at: (200, 0)),
            (id: "k", op: Const(0.5), at: (0, 100)),
            (id: "out", op: SurfaceOutput, in: (roughness: From("m"), metallic: From("k")), at: (400, 0)),
        ],
    )"#,
    );
    let animated: Vec<&str> = e
        .current()
        .unwrap()
        .animated
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(animated, ["m", "out", "t"]);
}
