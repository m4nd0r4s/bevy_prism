//! What the editor reads from the model (`prism_nodes::edit`, session G5): the ports of every node
//! (the variants of an enum switch, prism-c9z.49), the types of the wires, and the palette with
//! the library, the subgraphs and the graph's own properties (prism-c9z.39, c9z.46).

mod common;

use prism_nodes::edit::*;
use prism_nodes::{
    Graph, GraphStore, Kind, Lit, Node, Op, Property, SubPort, Ty, node_types, parse,
};

fn enum_graph() -> Graph {
    parse(
        r#"Graph(
    version: 1, kind: Surface, name: "q",
    properties: [Variant(name: "quality", ty: U32, values: ["Low", "Mid", "High"], default: Low)],
    nodes: [
        (id: "s", op: StaticSwitchEnum("quality"), in: (Low: Const(0.1), Mid: Const(0.2), High: Const(0.3)), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("s")), at: (200, 0)),
    ],
)"#,
    )
    .expect("parses")
}

#[test]
fn an_enum_switch_gets_one_port_per_variant_and_is_typed() {
    let g = enum_graph();
    let lib = common::lib();
    let store = GraphStore::new();
    let node = g.node("s").unwrap();
    let ports = input_ports(&g, node, &lib, &store);
    let names: Vec<&str> = ports.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        ["Low", "Mid", "High"],
        "the variants of the property"
    );
    let types = node_types(&g, &lib, &store);
    let outs = output_ports(&g, node, &lib, &store, &types);
    assert_eq!(outs.len(), 1);
    assert_eq!(
        outs[0].ty,
        Some(Ty::F32),
        "typed as the switches it compiles to"
    );
}

#[test]
fn ports_come_from_the_ops_the_library_and_the_store() {
    let lib = common::lib();
    let mut g = Graph::new("t", Kind::Surface);
    g.nodes.push(Node::new(
        "noise",
        Op::Call("bevy_prism::noise::fbm3".into()),
    ));
    g.nodes.push(Node::new("mix", Op::Mix));
    g.nodes.push(Node::new("split", Op::Split));
    let store = GraphStore::new();
    let ins = |id: &str| -> Vec<String> {
        input_ports(&g, g.node(id).unwrap(), &lib, &store)
            .into_iter()
            .map(|p| p.name)
            .collect()
    };
    assert_eq!(ins("mix"), ["a", "b", "t"]);
    assert!(ins("noise").contains(&"octaves".to_string()));
    // A split has x..w until its input is typed.
    let outs = output_ports(
        &g,
        g.node("split").unwrap(),
        &lib,
        &store,
        &Default::default(),
    );
    assert_eq!(outs.len(), 4);
}

#[test]
fn the_palette_lists_the_library_subgraphs_and_properties() {
    let lib = common::lib();
    let mut sub = Graph::new(
        "wet_grade",
        Kind::Subgraph {
            inputs: vec![SubPort {
                name: "x".into(),
                ty: Ty::F32,
            }],
            outputs: vec![SubPort {
                name: "y".into(),
                ty: Ty::VEC3,
            }],
        },
    );
    sub.nodes.push(Node::new("i", Op::SubInput("x".into())));
    let mut store = GraphStore::new();
    store.insert("materials/lib/wet_grade.pgraph", sub);
    let mut g = enum_graph();
    g.properties.push(Property::Param {
        name: "gain".into(),
        ty: Ty::F32,
        default: Lit::F32(1.0),
        ui: None,
        src: Default::default(),
    });
    let items = palette_items(&g, &lib, &store);
    let has = |k: &str| items.iter().any(|i| i.key == k);
    assert!(has("call:bevy_prism::noise::fbm3"), "the library");
    assert!(has("sub:materials/lib/wet_grade.pgraph"), "a subgraph");
    assert!(has("prop:gain"), "a property");
    assert!(has("switch_enum:quality"), "an enum switch");
    assert!(has("const:Color"), "the Color swatch");
    let sub = items
        .iter()
        .find(|i| i.key == "sub:materials/lib/wet_grade.pgraph")
        .unwrap();
    assert_eq!(sub.inputs, [("x".to_string(), Accepts::Fixed(Ty::F32))]);
    assert_eq!(sub.output, Some(Ty::VEC3));
    // The graph has an output already: it is not offered twice.
    assert!(!has("op:SurfaceOutput"));
    // A new node of an entry gets a free id.
    let n = new_node(&g, sub, (8.0, 16.0));
    assert_eq!(n.id, "wet_grade");
    assert_eq!(n.at, (8.0, 16.0));
}

#[test]
fn the_library_search_finds_a_function_by_keyword() {
    let lib = common::lib();
    let g = Graph::new("t", Kind::Surface);
    let items = palette_items(&g, &lib, &GraphStore::new());
    assert!(items.len() > 250, "the whole palette: {}", items.len());
    let hits = search(&items, "fbm", None);
    assert!(!hits.is_empty());
    assert!(items[hits[0]].key.contains("fbm"), "{}", items[hits[0]].key);
}
