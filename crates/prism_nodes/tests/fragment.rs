//! Copy and paste of a piece of a graph, promotion, renaming and reroutes (session G6): the
//! operations are pure functions of a graph, so they run here with no UI.

mod common;

use std::collections::BTreeSet;

use prism_nodes::edit::*;
use prism_nodes::fragment::{copy_fragment, paste_fragment, read_fragment};
use prism_nodes::{CompileOptions, Graph, Lit, Op, Property, Ty, Wire, compile, parse};

fn graph() -> Graph {
    parse(
        r#"Graph(
    version: 1, kind: Surface, name: "g",
    properties: [
        Param(name: "tint", ty: Color, default: Rgba(0.5, 0.5, 0.5, 1.0)),
        Variant(name: "fancy", ty: Bool, default: false),
    ],
    nodes: [
        (id: "a", op: Const(0.5), at: (0, 0)),
        (id: "b", op: Mul, in: (a: From("a"), b: Const(2.0)), at: (200, 0)),
        (id: "c", op: Add, in: (a: From("b"), b: From("ta")), at: (400, 0)),
        (id: "t", op: Property("tint"), at: (200, 100)),
        (id: "ta", op: Swizzle("x"), in: (v: From("t")), at: (300, 100)),
        (id: "sw", op: StaticSwitch("FANCY"), in: (on: Const(1.0), off: Const(0.0)), at: (400, 100)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("c")), at: (600, 0)),
    ],
    groups: [(title: "math", nodes: ["a", "b", "c"])],
)"#,
    )
    .expect("parses")
}

fn ids(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_fragment_keeps_inner_wires_constants_groups_and_the_properties_it_reads() {
    let g = graph();
    let text = copy_fragment(&g, &ids(&["a", "b", "c", "t", "ta"])).expect("copyable");
    let frag = read_fragment(&text).expect("the reader validates what the writer wrote");
    assert_eq!(frag.nodes.len(), 5);
    // `c` reads `t` and `b`: both inside.
    let c = frag.node("c").unwrap();
    assert!(matches!(&c.inputs.get("a").unwrap().wire, Wire::From(s, _) if s == "b"));
    assert!(matches!(&c.inputs.get("b").unwrap().wire, Wire::From(s, _) if s == "ta"));
    assert_eq!(
        frag.node("b").unwrap().inputs.get("b").unwrap().wire,
        Wire::Const(Lit::F32(2.0)),
        "the inline constant travels"
    );
    assert_eq!(frag.groups.len(), 1);
    assert_eq!(frag.groups[0].nodes, ["a", "b", "c"]);
    assert_eq!(frag.properties.len(), 1, "only `tint`, which `t` reads");
    assert_eq!(frag.properties[0].name(), "tint");
}

#[test]
fn a_wire_to_a_node_that_was_not_copied_is_dropped_and_outputs_are_never_copied() {
    let g = graph();
    let text = copy_fragment(&g, &ids(&["c", "out"])).unwrap();
    let frag = read_fragment(&text).unwrap();
    assert_eq!(frag.nodes.len(), 1, "the output is left behind");
    assert!(
        frag.node("c").unwrap().inputs.is_empty(),
        "both wires of `c` went to nodes that were not copied"
    );
    assert!(
        copy_fragment(&g, &ids(&["out"])).is_none(),
        "only an output: nothing to copy"
    );
    assert!(copy_fragment(&g, &ids(&[])).is_none());
}

#[test]
fn pasting_remaps_ids_moves_the_fragment_and_adds_the_missing_properties() {
    let g = graph();
    let text = copy_fragment(&g, &ids(&["b", "c", "t", "ta"])).unwrap();
    let frag = read_fragment(&text).unwrap();
    // Into the same graph: every id is taken.
    let mut same = g.clone();
    let pasted = paste_fragment(&mut same, &frag, (1000.0, 500.0));
    assert_eq!(pasted.ids.len(), 4);
    assert!(
        pasted.ids.iter().all(|i| g.node(i).is_none()),
        "fresh ids: {:?}",
        pasted.ids
    );
    assert!(pasted.properties.is_empty(), "`tint` exists");
    let nb = same.node(&pasted.ids[0]).unwrap();
    let nc = same.node(&pasted.ids[1]).unwrap();
    // The top left corner of the fragment (b at 200,0 and t at 200,100) lands at the paste point.
    assert_eq!(nb.at, (1000.0, 500.0));
    assert!(
        matches!(&nc.inputs.get("a").unwrap().wire, Wire::From(s, _) if *s == pasted.ids[0]),
        "the pasted wire reads the pasted node, not the original"
    );
    // Into an empty graph: the property comes along.
    let mut empty = Graph::new("e", prism_nodes::Kind::Surface);
    let pasted = paste_fragment(&mut empty, &frag, (0.0, 0.0));
    assert_eq!(pasted.properties, ["tint"]);
    assert!(empty.property("tint").is_some());
    let ids2: Vec<&str> = empty.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids2, ["b", "c", "t", "ta"], "free ids are kept");
}

#[test]
fn the_reader_refuses_what_is_not_a_fragment() {
    assert!(
        read_fragment("hello")
            .unwrap_err()
            .contains("does not hold a graph fragment")
    );
    let e = read_fragment(
        "Graph(version: 1, kind: Surface, name: \"x\", nodes: [(id: \"a\", op: Nope)])",
    )
    .unwrap_err();
    assert!(e.contains("unknown op"), "{e}");
    let out =
        "Graph(version: 1, kind: Surface, name: \"x\", nodes: [(id: \"o\", op: SurfaceOutput)])";
    assert!(
        read_fragment(out)
            .unwrap_err()
            .contains("outputs are not pasted")
    );
    let empty = "Graph(version: 1, kind: Surface, name: \"x\", nodes: [])";
    assert!(read_fragment(empty).unwrap_err().contains("no nodes"));
}

#[test]
fn promote_turns_a_const_into_a_param_and_keeps_the_node() {
    let mut g = graph();
    let name = promote(&mut g, "a", None).unwrap();
    assert_eq!(name, "a");
    let n = g.node("a").unwrap();
    assert_eq!(
        n.op,
        Op::Property("a".into()),
        "same node, now a property read"
    );
    match g.property("a").unwrap() {
        Property::Param { ty, default, .. } => {
            assert_eq!(*ty, Ty::F32);
            assert_eq!(*default, Lit::F32(0.5));
        }
        p => panic!("{p:?}"),
    }
    // The consumers still read it, and the graph still compiles.
    let c = compile(&g, &common::lib(), &CompileOptions::default());
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.wesl.contains("g::params.a"), "{}", c.wesl);
}

#[test]
fn promote_an_inline_constant_adds_a_property_node_wired_into_the_input() {
    let mut g = graph();
    let name = promote(&mut g, "b", Some("b")).unwrap();
    assert_eq!(name, "b_b");
    let prop = g
        .nodes
        .iter()
        .find(|n| n.op == Op::Property("b_b".into()))
        .expect("a property node");
    assert!(
        matches!(&g.node("b").unwrap().inputs.get("b").unwrap().wire, Wire::From(s, _) if *s == prop.id)
    );
    assert!(
        promote(&mut g, "b", Some("a")).is_err(),
        "`a` is wired, not a constant"
    );
    assert!(promote(&mut g, "t", None).is_err(), "not a Const");
    let mut bad = parse(
        "Graph(version: 1, kind: Surface, name: \"x\", nodes: [(id: \"k\", op: Const(true))])",
    )
    .unwrap();
    assert!(
        promote(&mut bad, "k", None)
            .unwrap_err()
            .contains("cannot become a param")
    );
}

#[test]
fn rename_property_follows_every_reader_and_refuses_clashes_and_bad_names() {
    let mut g = graph();
    rename_property(&mut g, "tint", "albedo").unwrap();
    assert!(g.property("albedo").is_some() && g.property("tint").is_none());
    assert_eq!(g.node("t").unwrap().op, Op::Property("albedo".into()));
    rename_property(&mut g, "fancy", "extra_fancy").unwrap();
    assert_eq!(
        g.node("sw").unwrap().op,
        Op::StaticSwitch("EXTRA_FANCY".into()),
        "the def of the variant in the condition"
    );
    assert!(
        rename_property(&mut g, "albedo", "extra_fancy")
            .unwrap_err()
            .contains("already")
    );
    assert!(rename_property(&mut g, "albedo", "9lives").is_err());
    assert!(
        rename_property(&mut g, "albedo", "params").is_err(),
        "reserved"
    );
    assert!(rename_property(&mut g, "nope", "x").is_err());
    let c = compile(&g, &common::lib(), &CompileOptions::default());
    assert!(c.ok(), "{:?}", c.diagnostics);
}

#[test]
fn a_reroute_goes_into_a_wire_and_the_graph_still_compiles() {
    let mut g = graph();
    let id = insert_reroute(&mut g, "c", "a", (300.0, 40.0)).unwrap();
    let r = g.node(&id).unwrap();
    assert_eq!(r.op, Op::Reroute);
    assert_eq!(r.at, (300.0, 40.0));
    assert!(matches!(&r.inputs.get("v").unwrap().wire, Wire::From(s, _) if s == "b"));
    assert!(
        matches!(&g.node("c").unwrap().inputs.get("a").unwrap().wire, Wire::From(s, _) if *s == id)
    );
    assert!(
        insert_reroute(&mut g, "c", "zzz", (0.0, 0.0)).is_err(),
        "no wire there"
    );
    let c = compile(&g, &common::lib(), &CompileOptions::default());
    assert!(c.ok(), "{:?}", c.diagnostics);
}

#[test]
fn property_names_are_checked_and_made_fresh() {
    assert!(valid_property_name("moss_amount").is_ok());
    assert!(valid_property_name("").is_err());
    assert!(valid_property_name("a b").is_err());
    assert!(valid_property_name("fn").is_err());
    let g = graph();
    assert_eq!(fresh_property_name(&g, "tint"), "tint_2");
    assert_eq!(fresh_property_name(&g, "gain"), "gain");
    assert_eq!(fresh_property_name(&g, "not valid"), "value");
}
