//! The post and particle targets in the editor, without UI (session G8): a hosted graph declares
//! what its host offers when it is opened (so the palette lists it), the members of a `Global` and
//! the ports of a subgraph are edited as text (prism-c9z.67), and a kind's ports change with one
//! command.
//!
//!   cargo test -p prism_inspector_core --test graph_targets

use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    ControlKind, ControlTarget, ControlValue, EditEnv, GraphEditor, NodesPanelCommand as C,
    Outcome, Pickers, PortList, PropertyPart, panel_command, panel_control,
};
use prism_nodes::{
    Graph, HostKind, HostLayout, HostParam, HostSchema, Kind, Op, Property, Ty, parse,
};

fn env() -> EditEnv {
    EditEnv {
        library: NodeLibrary::with_builtin().snapshot(),
        ..Default::default()
    }
}

fn embers_host() -> HostSchema {
    let mut h = HostSchema::new(HostKind::Particle, "embers", "game::Embers");
    h.params.push(HostParam {
        name: "lift".into(),
        ty: Ty::F32,
        range: Some((0.0, 5.0)),
    });
    h.curves.push(("size_over_life".into(), Ty::F32));
    h.gradients.push("color_over_life".into());
    h.bindable.push("lift".into());
    h.layout = Some(HostLayout {
        path: "bevy_prism::vfx::Particle".into(),
        attributes: vec![
            ("pos".into(), Ty::VEC3),
            ("size".into(), Ty::F32),
            ("color".into(), Ty::VEC4),
        ],
    });
    h
}

fn open(editor: &mut GraphEditor, text: &str, path: &str) {
    editor.apply(
        C::OpenGraph {
            path: path.into(),
            graph: Box::new(parse(text).expect("parses")),
        },
        &env(),
    );
}

fn graph(e: &GraphEditor) -> &Graph {
    &e.current().unwrap().graph
}

#[test]
fn a_hosted_particle_graph_declares_its_host_and_the_palette_lists_it() {
    let mut e = GraphEditor::default();
    e.hosts.push(embers_host());
    // A file that exists: opening it is not an edit.
    e.open_text(
        "vfx/embers.pgraph",
        r#"Graph(version: 1, kind: Particle, contract: "particle@1", name: "embers", host: "embers",
            nodes: [(id: "spawn", op: SpawnOutput), (id: "update", op: UpdateOutput)])"#,
        &env(),
    )
    .unwrap();
    let g = graph(&e);
    let Kind::Particle { attributes, layout } = &g.kind else {
        panic!("a particle graph")
    };
    assert_eq!(layout, &None);
    assert_eq!(
        attributes
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["pos", "size", "color"]
    );
    assert!(g.property("lift").is_some() && g.property("size_over_life").is_some());
    // Opening is not an edit: the filled graph is the baseline.
    assert!(!e.current().unwrap().dirty());
    // The ports of the outputs and the palette follow the host.
    let palette = e.current().unwrap().palette(&env());
    let keys: Vec<&str> = palette.iter().map(|i| i.key.as_str()).collect();
    for want in [
        "attribute:size",
        "curve:size_over_life",
        "gradient:color_over_life",
        "player_param:lift",
        "input:life01",
    ] {
        assert!(keys.contains(&want), "{want} is not in {keys:?}");
    }
    // A graph for another host is left alone.
    let mut other = GraphEditor::default();
    other.hosts.push(embers_host());
    open(
        &mut other,
        r#"Graph(version: 1, kind: Particle, contract: "particle@1", name: "x", host: "sparks",
            nodes: [(id: "spawn", op: SpawnOutput), (id: "update", op: UpdateOutput)])"#,
        "vfx/x.pgraph",
    );
    assert!(graph(&other).properties.is_empty());
}

#[test]
fn the_attributes_of_a_particle_graph_are_edited_as_text() {
    let mut e = GraphEditor::default();
    open(
        &mut e,
        r#"Graph(version: 1, kind: Particle(attributes: [(name: "pos", ty: Vec3)]), contract: "particle@1",
            name: "m", host: "m", nodes: [(id: "spawn", op: SpawnOutput), (id: "update", op: UpdateOutput)])"#,
        "vfx/m.pgraph",
    );
    let s = e.current().unwrap();
    let t = ControlTarget::Ports {
        list: PortList::Attributes,
    };
    let c = panel_control(s, &t, &Pickers::default()).unwrap();
    assert_eq!(
        c.kind,
        ControlKind::Text {
            value: "pos: Vec3".into()
        }
    );
    let cmd = panel_command(
        s,
        &t,
        &Pickers::default(),
        ControlValue::Text("pos: Vec3, heat: F32".into()),
        true,
    )
    .unwrap();
    assert_eq!(e.apply(cmd, &env()), Outcome::Done);
    let Kind::Particle { attributes, .. } = &graph(&e).kind else {
        panic!()
    };
    assert_eq!(attributes.len(), 2);
    // The output nodes have a port for it now, and undo takes it away.
    let s = e.current().unwrap();
    let ports = prism_nodes::edit::input_ports(
        &s.graph,
        s.graph.node("spawn").unwrap(),
        &env().library,
        &Default::default(),
    );
    assert!(ports.iter().any(|p| p.name == "heat"));
    e.apply(C::Undo, &env());
    assert_eq!(graph(&e).kind, parse_kind("pos: Vec3"));
    // Text that does not read is not a command.
    let s = e.current().unwrap();
    for bad in ["pos Vec3", "pos: Nope", "pos: Vec3, pos: F32", "1pos: F32"] {
        assert!(
            panel_command(
                s,
                &t,
                &Pickers::default(),
                ControlValue::Text(bad.into()),
                true
            )
            .is_none(),
            "{bad}"
        );
    }
}

fn parse_kind(text: &str) -> Kind {
    Kind::Particle {
        layout: None,
        attributes: prism_inspector_core::graph::parse_named_types(text)
            .unwrap()
            .into_iter()
            .map(|(name, ty)| prism_nodes::SubPort { name, ty })
            .collect(),
    }
}

#[test]
fn the_ports_of_a_subgraph_and_the_members_of_a_global_are_edited() {
    let mut e = GraphEditor::default();
    open(
        &mut e,
        r#"Graph(version: 1, kind: Subgraph(inputs: [(name: "a", ty: F32)], outputs: [(name: "r", ty: F32)]),
            contract: "subgraph@1", name: "sub",
            nodes: [(id: "a", op: SubInput("a")), (id: "r", op: SubOutput("r"), in: (v: From("a")))])"#,
        "materials/lib/sub.pgraph",
    );
    let pickers = Pickers::default();
    let s = e.current().unwrap();
    let t = ControlTarget::Ports {
        list: PortList::Inputs,
    };
    let cmd = panel_command(
        s,
        &t,
        &pickers,
        ControlValue::Text("a: F32, tint: Vec3".into()),
        true,
    )
    .unwrap();
    assert_eq!(e.apply(cmd, &env()), Outcome::Done);
    let Kind::Subgraph { inputs, outputs } = &graph(&e).kind else {
        panic!()
    };
    assert_eq!((inputs.len(), outputs.len()), (2, 1));
    // `SetKind` does not change the kind of a graph.
    assert!(matches!(
        e.apply(
            C::SetKind {
                kind: Box::new(Kind::Surface)
            },
            &env()
        ),
        Outcome::Rejected(_)
    ));
    // The members of a `Global`.
    let mut e = GraphEditor::default();
    open(
        &mut e,
        r#"Graph(version: 1, kind: Surface, name: "g",
            properties: [Global(name: "weather", fields: [(name: "wind", ty: F32)])],
            nodes: [(id: "out", op: SurfaceOutput)])"#,
        "materials/g.pgraph",
    );
    let s = e.current().unwrap();
    let t = ControlTarget::Prop {
        name: "weather".into(),
        part: PropertyPart::Members,
    };
    let c = panel_control(s, &t, &pickers).unwrap();
    assert_eq!(
        c.kind,
        ControlKind::Text {
            value: "wind: F32".into()
        }
    );
    let cmd = panel_command(
        s,
        &t,
        &pickers,
        ControlValue::Text("wind: F32, dir: Vec3".into()),
        true,
    )
    .unwrap();
    assert_eq!(e.apply(cmd, &env()), Outcome::Done);
    let Some(Property::Global { fields, .. }) = graph(&e).property("weather") else {
        panic!()
    };
    assert_eq!(fields.len(), 2);
    // A texture is not a member.
    let s = e.current().unwrap();
    assert!(
        panel_command(
            s,
            &t,
            &pickers,
            ControlValue::Text("t: Texture2d".into()),
            true
        )
        .is_none()
    );
    let _ = Op::Time;
}

/// prism-c9z.76: a host that registers after its graph was opened (or gains a field while it is
/// open) is filled in with one command, in one undo step.
#[test]
fn fill_from_host_declares_what_a_later_host_offers() {
    let mut e = GraphEditor::default();
    // The graph is opened first: nobody has registered `embers` yet.
    open(
        &mut e,
        r#"Graph(version: 1, kind: Particle, contract: "particle@1", name: "embers", host: "embers",
            nodes: [(id: "spawn", op: SpawnOutput), (id: "update", op: UpdateOutput)])"#,
        "vfx/embers.pgraph",
    );
    assert!(graph(&e).properties.is_empty());
    let msg = |o: Outcome| match o {
        Outcome::Rejected(m) => m,
        other => panic!("{other:?}"),
    };
    assert!(msg(e.apply(C::FillFromHost, &env())).contains("no host"));
    // The host registers: one command declares its fields, as opening would have.
    e.hosts.push(embers_host());
    assert_eq!(e.apply(C::FillFromHost, &env()), Outcome::Done);
    let names: Vec<&str> = graph(&e).properties.iter().map(|p| p.name()).collect();
    assert_eq!(names, ["lift", "size_over_life", "color_over_life"]);
    assert!(
        e.current()
            .unwrap()
            .notice
            .clone()
            .unwrap()
            .contains("Filled")
    );
    // Again: nothing new, and no history step.
    let revision = e.current().unwrap().revision;
    e.apply(C::FillFromHost, &env());
    assert_eq!(e.current().unwrap().revision, revision);
    assert!(
        e.current()
            .unwrap()
            .notice
            .clone()
            .unwrap()
            .contains("offers nothing")
    );
    // The Rust type gains a `#[param]`: the next fill adds only that, and undo takes it back.
    e.hosts[0].params.push(HostParam {
        name: "sway".into(),
        ty: Ty::F32,
        range: None,
    });
    e.apply(C::FillFromHost, &env());
    assert_eq!(graph(&e).properties.len(), 4);
    e.apply(C::Undo, &env());
    assert_eq!(graph(&e).properties.len(), 3);
}
