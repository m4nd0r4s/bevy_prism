//! Mute (proposal §4.2, M1): a muted node is bypassed by the compiler. Its consumers read the
//! first input that converts to its output type, a `Const` becomes a zero, an output node cannot
//! be muted, the flag is saved in the `.pgraph`, and a muted node costs nothing in the text.

mod common;

use common::*;
use prism_nodes::{
    CompileOptions, Graph, GraphStore, Lit, NodeLibrary, can_mute, compile, node_types, parse,
    write,
};

const HEAD: &str = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "muted",
    host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [
        Param(name: "tint", ty: Color, default: Rgba(0.8, 0.4, 0.2, 1.0)),
        Param(name: "amount", ty: F32, default: 0.5),
    ],
    nodes: [
"#;

fn graph_of(nodes: &str) -> Graph {
    parse(&format!("{HEAD}{nodes}    ],\n)\n")).expect("reads")
}

fn text(g: &Graph) -> String {
    let c = compile(g, &lib(), &opts("muted"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    c.wesl
}

/// A muted `Mul` passes `a` through: the text is the one of the graph where the `Mul` is not there.
#[test]
fn a_muted_mul_compiles_like_the_graph_without_it() {
    let muted = graph_of(
        r#"        (id: "tint", op: Property("tint"), at: (0, 0)),
        (id: "amount", op: Property("amount"), at: (0, 100)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("tint", "rgba")), at: (200, 0)),
        (id: "mul", op: Mul, in: (a: From("rgb"), b: From("amount")), mute: true, at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("mul")), at: (600, 0)),
"#,
    );
    let without = graph_of(
        r#"        (id: "tint", op: Property("tint"), at: (0, 0)),
        (id: "amount", op: Property("amount"), at: (0, 100)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("tint", "rgba")), at: (200, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("rgb")), at: (600, 0)),
"#,
    );
    let unmuted = graph_of(
        r#"        (id: "tint", op: Property("tint"), at: (0, 0)),
        (id: "amount", op: Property("amount"), at: (0, 100)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("tint", "rgba")), at: (200, 0)),
        (id: "mul", op: Mul, in: (a: From("rgb"), b: From("amount")), at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("mul")), at: (600, 0)),
"#,
    );
    let (m, w, u) = (text(&muted), text(&without), text(&unmuted));
    assert_eq!(m, w, "muted == the Mul is not there");
    assert_ne!(m, u, "and it is not the unmuted text");
    assert!(u.contains("* "), "the unmuted text multiplies: {u}");
    assert!(
        !m.contains("params.amount"),
        "the muted node does not read `amount`: {m}"
    );
    assert_golden("u8/mute_passthrough.wesl", &m);
}

/// The first input whose type converts to the output's: a scalar `a` converts to the `vec3` the
/// `Mul` makes (a splat), so it is the one that passes, before `b`.
#[test]
fn the_first_input_that_converts_to_the_output_type_passes() {
    let g = graph_of(
        r#"        (id: "tint", op: Property("tint"), at: (0, 0)),
        (id: "amount", op: Property("amount"), at: (0, 100)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("tint", "rgba")), at: (200, 0)),
        (id: "mul", op: Mul, in: (a: From("amount"), b: From("rgb")), mute: true, at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("mul")), at: (600, 0)),
"#,
    );
    let t = text(&g);
    assert!(t.contains("params.amount"), "{t}");
    assert!(!t.contains("params.tint"), "b is not read: {t}");
}

/// A node whose first input has no wire passes the first one that has.
#[test]
fn an_unwired_input_is_skipped() {
    let g = graph_of(
        r#"        (id: "tint", op: Property("tint"), at: (0, 0)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("tint", "rgba")), at: (200, 0)),
        (id: "mul", op: Mul, in: (b: From("rgb")), mute: true, at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("mul")), at: (600, 0)),
"#,
    );
    let t = text(&g);
    assert!(t.contains("params.tint"), "{t}");
}

/// A muted `Const` outputs a zero; the flag on an output node is ignored by the compiler.
#[test]
fn a_muted_const_is_a_zero_and_an_output_cannot_be_muted() {
    let g = graph_of(
        r#"        (id: "c", op: Const(0.75), mute: true, at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("c")), mute: true, at: (200, 0)),
"#,
    );
    let t = text(&g);
    assert!(t.contains("s.roughness = 0.0"), "{t}");
    assert!(!t.contains("0.75"), "{t}");
    assert!(can_mute(&g, "c", &lib(), &GraphStore::new()).is_ok());
    assert_eq!(
        can_mute(&g, "out", &lib(), &GraphStore::new()).unwrap_err(),
        "an output node cannot be muted"
    );
}

/// A node that nothing can pass through is refused (`Sample Texture2d`: a texture and a `vec2` do
/// not convert to the `vec4` it makes), a `Mul` is not.
#[test]
fn a_node_with_no_input_that_passes_is_refused() {
    let g = graph_of(
        r#"        (id: "uv", op: Input("uv"), at: (0, 0)),
        (id: "mul", op: Mul, in: (a: From("uv"), b: Const(2.0)), at: (200, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("mul")), at: (400, 0)),
"#,
    );
    let mut g = g;
    g.properties.push(prism_nodes::Property::Texture {
        name: "albedo".into(),
        dim: prism_nodes::Dim::D2,
        optional: false,
        src: Default::default(),
    });
    g.nodes.push(prism_nodes::Node::new(
        "albedo",
        prism_nodes::Op::Property("albedo".into()),
    ));
    g.nodes.push(
        prism_nodes::Node::new("sample", prism_nodes::Op::SampleTexture2d)
            .with("tex", prism_nodes::Wire::from("albedo"))
            .with("uv", prism_nodes::Wire::from("uv")),
    );
    let store = GraphStore::new();
    assert_eq!(
        can_mute(&g, "sample", &lib(), &store).unwrap_err(),
        "no input passes through"
    );
    assert!(can_mute(&g, "mul", &lib(), &store).is_ok());
}

/// A chain of muted nodes passes through all of them.
#[test]
fn muted_nodes_in_a_row_pass_through_every_one() {
    let g = graph_of(
        r#"        (id: "amount", op: Property("amount"), at: (0, 0)),
        (id: "a", op: Add, in: (a: From("amount"), b: Const(1.0)), mute: true, at: (200, 0)),
        (id: "b", op: Mul, in: (a: From("a"), b: Const(3.0)), mute: true, at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("b")), at: (600, 0)),
"#,
    );
    let t = text(&g);
    assert!(t.contains("s.roughness = muted::params.amount"), "{t}");
}

/// Muting changes the text, and the node keeps its id for the diagnostics and the previews: the
/// types the editor reads are the unmuted ones.
#[test]
fn the_editor_still_types_a_muted_node() {
    let g = graph_of(
        r#"        (id: "amount", op: Property("amount"), at: (0, 0)),
        (id: "mul", op: Mul, in: (a: From("amount"), b: Const(2.0)), mute: true, at: (200, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("mul")), at: (400, 0)),
"#,
    );
    let types = node_types(&g, &NodeLibrary::empty(), &GraphStore::new());
    assert_eq!(types["mul"][0].1, prism_nodes::Ty::F32);
}

/// `mute: true` is in the file, round-trips in canonical form, and a file without it loads as
/// not muted.
#[test]
fn the_flag_is_saved_in_the_file() {
    let with = graph_of(
        r#"        (id: "c", op: Const(0.5), mute: true, at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("c")), at: (200, 0)),
"#,
    );
    assert!(with.node("c").unwrap().mute);
    assert!(!with.node("out").unwrap().mute);
    let text = write(&with);
    assert!(
        text.contains(r#"(id: "c", op: Const(0.5), mute: true, at: (0, 0))"#),
        "{text}"
    );
    assert_eq!(parse(&text).unwrap(), with);
    let without = text.replace(", mute: true", "");
    assert!(!parse(&without).unwrap().node("c").unwrap().mute);
    let bad = text.replace("mute: true", "mute: 1");
    assert!(parse(&bad).unwrap_err().to_string().contains("mute"));
}

/// A muted node inside a subgraph is bypassed too.
#[test]
fn a_muted_node_in_a_subgraph_is_bypassed() {
    let sub = parse(
        r#"Graph(
    version: 1,
    kind: Subgraph(inputs: [(name: "x", ty: F32)], outputs: [(name: "y", ty: F32)]),
    contract: "subgraph@1",
    name: "twice",
    host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [],
    nodes: [
        (id: "x", op: SubInput("x"), at: (0, 0)),
        (id: "m", op: Mul, in: (a: From("x"), b: Const(2.0)), mute: true, at: (200, 0)),
        (id: "out", op: SubOutput("y"), in: (v: From("m")), at: (400, 0)),
    ],
)
"#,
    )
    .expect("reads");
    let mut store = GraphStore::new();
    store.insert("materials/lib/twice.pgraph", sub);
    let g = graph_of(
        r#"        (id: "amount", op: Property("amount"), at: (0, 0)),
        (id: "t", op: Subgraph("materials/lib/twice.pgraph"), in: (x: From("amount")), at: (200, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("t")), at: (400, 0)),
"#,
    );
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/muted.pgraph".into(),
            store,
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(!c.wesl.contains("* 2.0"), "{}", c.wesl);
    let _ = Lit::F32(0.0);
}
