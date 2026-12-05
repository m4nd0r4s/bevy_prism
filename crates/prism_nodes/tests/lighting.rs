//! Subgraphs and lighting (proposal §3.3, §3.5; session G3): the text goldens of a subgraph, a
//! light chain, an ambient chain, a shared `Light` graph and `Custom` forwarding; the errors of
//! every class the session adds; the "route through custom" fix; the preview mode.
//! `prism_asset/tests/graph_lighting.rs` composes and validates the same goldens with naga.

mod common;

use common::*;
use prism_nodes::store::light_module;
use prism_nodes::{
    CompileOptions, Compiled, GraphStore, Kind, Mode, Op, compile, parse,
    store::{Dependency, dependencies},
};

/// The files of `tests/golden/g3` by the asset path a graph names them with.
const FILES: &[(&str, &str)] = &[
    ("materials/lib/wet_grade.pgraph", "g3/lib/wet_grade.pgraph"),
    ("materials/lights/toon.pgraph", "g3/lights/toon.pgraph"),
];

const LIGHT_MODULE: (&str, &str) = ("materials/toon_light.wesl", "g3/toon_light.wesl");

/// A store with everything the g3 graphs name.
fn store() -> GraphStore {
    let mut s = GraphStore::new();
    for (path, rel) in FILES {
        s.insert(path, graph(rel));
    }
    s.insert_light_module(light_module(LIGHT_MODULE.0, &read(LIGHT_MODULE.1)).unwrap());
    s
}

fn compile_g3(name: &str) -> (prism_nodes::Graph, Compiled) {
    let g = graph(&format!("g3/{name}.pgraph"));
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: format!("materials/{name}.pgraph"),
            store: store(),
            ..Default::default()
        },
    );
    (g, c)
}

const GOLDENS: &[&str] = &[
    "wet_stone",
    "wet_plain",
    "toon_chain",
    "ambient_chain",
    "toon_a",
    "toon_b",
    "custom_forward",
];

#[test]
fn g3_goldens() {
    for name in GOLDENS {
        let (_, c) = compile_g3(name);
        assert!(c.ok(), "{name}: {:#?}", c.diagnostics);
        assert!(
            c.diagnostics.is_empty(),
            "{name}: unexpected warnings {:?}",
            c.diagnostics
        );
        assert_golden(&format!("g3/{name}.wesl"), &c.wesl);
    }
}

/// A subgraph and a light graph compile on their own (a function, and `light()`).
#[test]
fn a_subgraph_and_a_light_graph_compile_alone() {
    for (path, rel) in FILES {
        let g = graph(rel);
        let c = compile(
            &g,
            &lib(),
            &CompileOptions {
                path: path.to_string(),
                store: store(),
                ..Default::default()
            },
        );
        assert!(c.ok(), "{path}: {:#?}", c.diagnostics);
        assert_golden(&rel.replace(".pgraph", ".wesl"), &c.wesl);
    }
}

/// Two materials with different layouts share the light graph: its properties join each layout.
#[test]
fn a_light_graph_merges_its_properties_into_the_layout() {
    let layout = |name: &str| -> Vec<String> {
        let (_, c) = compile_g3(name);
        c.layout
            .unwrap()
            .properties
            .iter()
            .map(|p| p.name().to_string())
            .collect()
    };
    assert_eq!(layout("toon_a"), ["tint", "bands", "softness"]);
    assert_eq!(layout("toon_b"), ["stripes", "tint", "bands", "softness"]);
}

/// The subgraph's function is emitted once however many times it is called, and with two outputs
/// it returns a struct.
#[test]
fn a_subgraph_is_one_function_with_an_out_struct() {
    let (_, c) = compile_g3("wet_stone");
    assert_eq!(c.wesl.matches("fn wet_grade(").count(), 1, "{}", c.wesl);
    assert_eq!(c.wesl.matches("wet_grade(").count(), 3, "{}", c.wesl);
    assert!(c.wesl.contains("struct WetGradeOut {"), "{}", c.wesl);
    // The texture input is two parameters.
    assert!(
        c.wesl
            .contains("mask: texture_2d<f32>, mask_sampler: sampler"),
        "{}",
        c.wesl
    );
}

/// What a loader must read for a graph.
#[test]
fn dependencies_are_the_subgraphs_the_light_graph_and_the_light_module() {
    let g = graph("g3/wet_stone.pgraph");
    assert_eq!(
        dependencies(&g),
        [Dependency::Graph("materials/lib/wet_grade.pgraph".into())]
    );
    assert_eq!(
        dependencies(&graph("g3/toon_a.pgraph")),
        [Dependency::Graph("materials/lights/toon.pgraph".into())]
    );
    assert_eq!(
        dependencies(&graph("g3/custom_forward.pgraph")),
        [Dependency::LightModule("materials/toon_light.wesl".into())]
    );
    // `missing` asks again for what a subgraph calls in turn.
    let mut s = GraphStore::new();
    assert_eq!(s.missing(&g).len(), 1);
    s.insert(
        "materials/lib/wet_grade.pgraph",
        graph("g3/lib/wet_grade.pgraph"),
    );
    assert!(s.missing(&g).is_empty());
}

/// The text depends on the graph and its subgraphs, not on node ids, order or positions.
#[test]
fn a_light_chain_is_deterministic() {
    use prism_nodes::{Node, Wire};
    let (g, want) = compile_g3("toon_chain");
    let mut h = g.clone();
    h.nodes.reverse();
    for n in &mut h.nodes {
        n.id = format!("z_{}", n.id);
        n.at = (n.at.0 + 40.0, n.at.1 - 7.0);
        for p in &mut n.inputs.0 {
            if let Wire::From(s, _) = &mut p.wire {
                *s = format!("z_{s}");
            }
        }
    }
    let _ = Node::new;
    let got = compile(
        &h,
        &lib(),
        &CompileOptions {
            path: "materials/toon_chain.pgraph".into(),
            store: store(),
            ..Default::default()
        },
    );
    assert_eq!(got.wesl, want.wesl);
}

/// `model: Lit` with a `LightOutput` in the graph compiles, with a warning (it is ignored).
#[test]
fn a_light_output_with_another_model_is_ignored_with_a_warning() {
    let mut g = graph("g3/toon_chain.pgraph");
    g.settings.model = prism_nodes::Model::Toon;
    let c = compile(&g, &lib(), &opts("toon_chain"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    let w = c
        .diagnostics
        .iter()
        .find(|d| !d.is_error())
        .expect("a warning");
    assert!(w.message.contains("`LightOutput` is ignored"), "{w}");
    assert!(!c.wesl.contains("fn light("));
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

struct Case {
    name: &'static str,
    graph: String,
    /// Extra graphs the case's store holds, by path.
    store: Vec<(&'static str, String)>,
    light_module: Option<(&'static str, &'static str)>,
}

fn surface(model: &str, props: &str, nodes: &str) -> String {
    format!(
        "Graph(\n    version: 1,\n    kind: Surface,\n    name: \"bad\",\n    settings: (model: {model}),\n    properties: [{props}],\n    nodes: [\n{nodes}\n    ],\n)\n"
    )
}

fn subgraph(inputs: &str, outputs: &str, nodes: &str) -> String {
    format!(
        "Graph(\n    version: 1,\n    kind: Subgraph(inputs: [{inputs}], outputs: [{outputs}]),\n    contract: \"subgraph@1\",\n    name: \"inner\",\n    nodes: [\n{nodes}\n    ],\n)\n"
    )
}

fn light_graph(props: &str, nodes: &str) -> String {
    format!(
        "Graph(\n    version: 1,\n    kind: Light,\n    contract: \"light@1\",\n    name: \"lt\",\n    properties: [{props}],\n    nodes: [\n{nodes}\n    ],\n)\n"
    )
}

const OUT: &str = "        (id: \"out\", op: SurfaceOutput, at: (0, 0)),";

fn cases() -> Vec<Case> {
    let f32_in = "(name: \"x\", ty: F32)";
    let lo = |from: &str| {
        format!(
            "        (id: \"lo\", op: LightOutput, in: (radiance: From(\"{from}\")), at: (200, 0)),"
        )
    };
    vec![
        Case {
            name: "subgraph_reads_a_property",
            graph: surface(
                "Lit",
                "Param(name: \"gain\", ty: F32, default: 1.0)",
                "        (id: \"s\", op: Subgraph(\"inner.pgraph\"), in: (x: Const(1.0)), at: (0, 0)),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0)),",
            ),
            store: vec![(
                "inner.pgraph",
                subgraph(
                    f32_in,
                    "(name: \"y\", ty: F32)",
                    "        (id: \"g\", op: Property(\"gain\"), at: (0, 0)),\n        (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"g\")), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "subgraph_reads_input_and_varying",
            graph: surface(
                "Lit",
                "",
                "        (id: \"s\", op: Subgraph(\"inner.pgraph\"), in: (x: Const(1.0)), at: (0, 0)),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0)),",
            ),
            store: vec![(
                "inner.pgraph",
                subgraph(
                    f32_in,
                    "(name: \"y\", ty: F32)",
                    "        (id: \"t\", op: Time, at: (0, 0)),\n        (id: \"uv\", op: Input(\"uv\"), at: (0, 0)),\n        (id: \"ux\", op: Swizzle(\"x\"), in: (v: From(\"uv\")), at: (0, 0)),\n        (id: \"sum\", op: Add, in: (a: From(\"t\"), b: From(\"ux\")), at: (0, 0)),\n        (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"sum\")), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "subgraph_reads_the_light",
            graph: surface(
                "Lit",
                "",
                "        (id: \"s\", op: Subgraph(\"inner.pgraph\"), in: (x: Const(1.0)), at: (0, 0)),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0)),",
            ),
            store: vec![(
                "inner.pgraph",
                subgraph(
                    f32_in,
                    "(name: \"y\", ty: F32)",
                    "        (id: \"sh\", op: LightInput(\"shadow\"), at: (0, 0)),\n        (id: \"std\", op: Call(\"bevy_prism::light_std::lambert\"), at: (0, 0)),\n        (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"sh\")), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "subgraph_recursion",
            graph: surface(
                "Lit",
                "",
                "        (id: \"s\", op: Subgraph(\"a.pgraph\"), in: (x: Const(1.0)), at: (0, 0)),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0)),",
            ),
            store: vec![
                (
                    "a.pgraph",
                    subgraph(
                        f32_in,
                        "(name: \"y\", ty: F32)",
                        "        (id: \"i\", op: SubInput(\"x\"), at: (0, 0)),\n        (id: \"c\", op: Subgraph(\"b.pgraph\"), in: (x: From(\"i\")), at: (0, 0)),\n        (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"c\")), at: (0, 0)),",
                    ),
                ),
                (
                    "b.pgraph",
                    subgraph(
                        f32_in,
                        "(name: \"y\", ty: F32)",
                        "        (id: \"i\", op: SubInput(\"x\"), at: (0, 0)),\n        (id: \"c\", op: Subgraph(\"a.pgraph\"), in: (x: From(\"i\")), at: (0, 0)),\n        (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"c\")), at: (0, 0)),",
                    ),
                ),
            ],
            light_module: None,
        },
        Case {
            name: "subgraph_not_found",
            graph: surface(
                "Lit",
                "",
                "        (id: \"s\", op: Subgraph(\"materials/lib/wet_grad.pgraph\"), in: (x: Const(1.0)), at: (0, 0)),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0)),",
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "subgraph_without_its_output_node",
            graph: surface(
                "Lit",
                "",
                "        (id: \"s\", op: Subgraph(\"inner.pgraph\"), in: (x: Const(1.0)), at: (0, 0)),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\", \"y\")), at: (0, 0)),",
            ),
            store: vec![(
                "inner.pgraph",
                subgraph(
                    f32_in,
                    "(name: \"y\", ty: F32), (name: \"z\", ty: F32)",
                    "        (id: \"o\", op: SubOutput(\"y\"), in: (v: Const(1.0)), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "subgraph_stage_in_a_light_chain",
            graph: surface(
                "Graph",
                "Texture(name: \"mask\", dim: D2)",
                &format!(
                    "        (id: \"m\", op: Property(\"mask\"), at: (0, 0)),\n        (id: \"s\", op: Subgraph(\"inner.pgraph\"), in: (m: From(\"m\"), uv: Const((0.5, 0.5))), at: (0, 0)),\n{OUT}\n{}",
                    lo("s")
                ),
            ),
            store: vec![(
                "inner.pgraph",
                subgraph(
                    "(name: \"m\", ty: Texture2d), (name: \"uv\", ty: Vec2)",
                    "(name: \"y\", ty: F32)",
                    "        (id: \"mi\", op: SubInput(\"m\"), at: (0, 0)),\n        (id: \"ui\", op: SubInput(\"uv\"), at: (0, 0)),\n        (id: \"t\", op: SampleTexture2d, in: (tex: From(\"mi\"), uv: From(\"ui\")), at: (0, 0)),\n        (id: \"r\", op: Swizzle(\"r\"), in: (v: From(\"t\")), at: (0, 0)),\n        (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"r\")), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "surface_value_in_the_light_chain",
            graph: surface(
                "Graph",
                "",
                &format!(
                    "        (id: \"uv\", op: Input(\"time\"), at: (0, 0)),\n{OUT}\n{}",
                    lo("uv")
                ),
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "derivative_in_the_light_chain",
            graph: surface(
                "Graph",
                "",
                &format!(
                    "        (id: \"n\", op: LightInput(\"N\"), at: (0, 0)),\n        (id: \"d\", op: Ddx, in: (x: From(\"n\")), at: (0, 0)),\n{OUT}\n{}",
                    lo("d")
                ),
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "ambient_input_in_the_light_chain",
            graph: surface(
                "Graph",
                "",
                &format!(
                    "        (id: \"n\", op: AmbientInput(\"N\"), at: (0, 0)),\n{OUT}\n{}",
                    lo("n")
                ),
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "light_node_in_the_ambient_chain",
            graph: surface(
                "Graph",
                "",
                &format!(
                    "        (id: \"n\", op: LightInput(\"N\"), at: (0, 0)),\n        (id: \"z\", op: Const(0.0), at: (0, 0)),\n{OUT}\n{}\n        (id: \"ao\", op: AmbientOutput, in: (radiance: From(\"n\")), at: (200, 100)),",
                    lo("z")
                ),
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "unknown_light_field",
            graph: surface(
                "Graph",
                "",
                &format!(
                    "        (id: \"n\", op: LightInput(\"normal\"), at: (0, 0)),\n{OUT}\n{}",
                    lo("n")
                ),
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "model_graph_without_a_light_output",
            graph: surface("Graph", "", OUT),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "own_light_output_and_a_light_graph",
            graph: surface(
                "Graph(\"lt.pgraph\")",
                "",
                &format!(
                    "        (id: \"z\", op: Const(0.0), at: (0, 0)),\n{OUT}\n{}",
                    lo("z")
                ),
            ),
            store: vec![(
                "lt.pgraph",
                light_graph(
                    "",
                    "        (id: \"z\", op: Const(0.0), at: (0, 0)),\n        (id: \"lo\", op: LightOutput, in: (radiance: From(\"z\")), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "light_graph_property_clash",
            graph: surface(
                "Graph(\"lt.pgraph\")",
                "Param(name: \"bands\", ty: F32, default: 3.0)",
                OUT,
            ),
            store: vec![(
                "lt.pgraph",
                light_graph(
                    "Param(name: \"bands\", ty: F32, default: 4.0)",
                    "        (id: \"z\", op: Const(0.0), at: (0, 0)),\n        (id: \"lo\", op: LightOutput, in: (radiance: From(\"z\")), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "light_graph_of_the_wrong_kind",
            graph: surface("Graph(\"inner.pgraph\")", "", OUT),
            store: vec![(
                "inner.pgraph",
                subgraph(
                    f32_in,
                    "(name: \"y\", ty: F32)",
                    "        (id: \"o\", op: SubOutput(\"y\"), in: (v: Const(1.0)), at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "light_graph_with_a_surface_output",
            graph: surface("Graph(\"lt.pgraph\")", "", OUT),
            store: vec![(
                "lt.pgraph",
                light_graph(
                    "",
                    "        (id: \"z\", op: Const(0.0), at: (0, 0)),\n        (id: \"lo\", op: LightOutput, in: (radiance: From(\"z\")), at: (0, 0)),\n        (id: \"so\", op: SurfaceOutput, at: (0, 0)),",
                ),
            )],
            light_module: None,
        },
        Case {
            name: "custom_light_module_not_found",
            graph: format!(
                "Graph(\n    version: 1,\n    kind: Surface,\n    name: \"bad\",\n    settings: (model: Custom, light: Wesl(\"materials/gone.wesl\")),\n    nodes: [\n{OUT}\n    ],\n)\n"
            ),
            store: vec![],
            light_module: None,
        },
        Case {
            name: "custom_light_module_without_light",
            graph: format!(
                "Graph(\n    version: 1,\n    kind: Surface,\n    name: \"bad\",\n    settings: (model: Custom, light: Wesl(\"materials/no_light.wesl\")),\n    nodes: [\n{OUT}\n    ],\n)\n"
            ),
            store: vec![],
            light_module: Some((
                "materials/no_light.wesl",
                "fn lights(l: LightInput) -> vec3<f32> { return vec3<f32>(0.0); }",
            )),
        },
    ]
}

fn compile_case(c: &Case) -> Compiled {
    let g = parse(&c.graph).unwrap_or_else(|e| panic!("{}: {e}", c.name));
    let mut s = GraphStore::new();
    for (p, text) in &c.store {
        s.insert(
            p,
            parse(text).unwrap_or_else(|e| panic!("{}: {p}: {e}", c.name)),
        );
    }
    if let Some((p, text)) = c.light_module {
        s.insert_light_module(light_module(p, text).unwrap());
    }
    compile(
        &g,
        &lib(),
        &CompileOptions {
            path: format!("materials/{}.pgraph", c.name),
            store: s,
            ..Default::default()
        },
    )
}

#[test]
fn g3_errors_golden() {
    let mut out = String::new();
    for c in cases() {
        let compiled = compile_case(&c);
        assert!(!compiled.ok(), "{} compiled", c.name);
        assert!(compiled.wesl.is_empty(), "{}: text despite errors", c.name);
        out.push_str(&format!("=== {}\n", c.name));
        for d in &compiled.diagnostics {
            let mut d = d.clone();
            if d.file.is_empty() {
                d.attach_source(&format!("materials/{}.pgraph", c.name), &c.graph);
            } else if let Some((_, text)) = c.store.iter().find(|(p, _)| *p == d.file) {
                let file = d.file.clone();
                d.attach_source(&file, text);
            }
            out.push_str(&d.to_string());
            out.push_str("\n\n");
        }
    }
    assert_golden("g3/errors.txt", &out);
}

/// A subgraph's diagnostics say which file they are in.
#[test]
fn an_error_in_a_subgraph_names_its_file() {
    let cases = cases();
    let c = cases
        .iter()
        .find(|c| c.name == "subgraph_reads_a_property")
        .unwrap();
    let compiled = compile_case(c);
    let d = compiled.errors().next().unwrap();
    assert_eq!(d.code, "graph::subgraph");
    assert_eq!(d.file, "inner.pgraph");
    assert_eq!(d.node.as_deref(), Some("g"));
}

/// Every class of error has the expected code.
#[test]
fn g3_errors_have_their_codes() {
    let want: &[(&str, &str)] = &[
        ("subgraph_reads_a_property", "graph::subgraph"),
        ("subgraph_reads_input_and_varying", "graph::subgraph"),
        ("subgraph_reads_the_light", "graph::subgraph"),
        ("subgraph_recursion", "graph::subgraph"),
        ("subgraph_not_found", "graph::subgraph"),
        ("subgraph_without_its_output_node", "graph::structure"),
        ("subgraph_stage_in_a_light_chain", "graph::stage"),
        ("surface_value_in_the_light_chain", "graph::stage"),
        ("derivative_in_the_light_chain", "graph::stage"),
        ("ambient_input_in_the_light_chain", "graph::stage"),
        ("light_node_in_the_ambient_chain", "graph::stage"),
        ("unknown_light_field", "graph::input"),
        ("model_graph_without_a_light_output", "graph::structure"),
        ("own_light_output_and_a_light_graph", "graph::structure"),
        ("light_graph_property_clash", "graph::property"),
        ("light_graph_of_the_wrong_kind", "graph::contract"),
        ("light_graph_with_a_surface_output", "graph::structure"),
        ("custom_light_module_not_found", "graph::contract"),
        ("custom_light_module_without_light", "graph::contract"),
    ];
    let all = cases();
    for (name, code) in want {
        let c = all.iter().find(|c| c.name == *name).expect(name);
        let compiled = compile_case(c);
        let d = compiled.errors().next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(d.code, *code, "{name}: {d}");
        assert!(d.help.is_some(), "{name}: {d}");
    }
    assert_eq!(want.len(), all.len());
}

/// The clash names both files.
#[test]
fn a_property_clash_names_both_files() {
    let all = cases();
    let c = all
        .iter()
        .find(|c| c.name == "light_graph_property_clash")
        .unwrap();
    let d = compile_case(c).errors().next().unwrap().clone();
    assert!(
        d.message
            .contains("materials/light_graph_property_clash.pgraph"),
        "{d}"
    );
    assert!(d.message.contains("`lt.pgraph`"), "{d}");
}

// ---------------------------------------------------------------------------
// Reading and writing the new ops
// ---------------------------------------------------------------------------

#[test]
fn the_g3_graphs_are_canonical_and_round_trip() {
    for rel in [
        "g3/wet_stone.pgraph",
        "g3/wet_plain.pgraph",
        "g3/toon_chain.pgraph",
        "g3/ambient_chain.pgraph",
        "g3/toon_a.pgraph",
        "g3/toon_b.pgraph",
        "g3/custom_forward.pgraph",
        "g3/lib/wet_grade.pgraph",
        "g3/lights/toon.pgraph",
    ] {
        let text = read(rel);
        let g = parse(&text).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_golden(rel, &prism_nodes::write(&g));
        let again = parse(&prism_nodes::write(&g)).unwrap();
        assert_eq!(prism_nodes::write(&again), prism_nodes::write(&g), "{rel}");
    }
}

#[test]
fn the_kinds_and_ops_of_g3_are_read() {
    let g = graph("g3/wet_stone.pgraph");
    assert!(
        g.nodes
            .iter()
            .any(|n| matches!(&n.op, Op::Subgraph(p) if p == "materials/lib/wet_grade.pgraph"))
    );
    let sub = graph("g3/lib/wet_grade.pgraph");
    let Kind::Subgraph { inputs, outputs } = &sub.kind else {
        panic!("a subgraph")
    };
    assert_eq!((inputs.len(), outputs.len()), (6, 2));
    assert!(
        sub.nodes
            .iter()
            .any(|n| matches!(&n.op, Op::SubInput(x) if x == "mask"))
    );
    assert!(
        sub.nodes
            .iter()
            .any(|n| matches!(&n.op, Op::SubOutput(x) if x == "roughness"))
    );
    let _ = Mode::Live;
}

// ---------------------------------------------------------------------------
// The "route through custom" fix
// ---------------------------------------------------------------------------

const ROUTED: &str = r#"Graph(
    version: 1,
    kind: Surface,
    name: "routed",
    settings: (model: Graph),
    properties: [Param(name: "k", ty: F32, default: 2.0)],
    nodes: [
        (id: "uv", op: Input("uv"), at: (0, 0)),
        (id: "scaled", op: Mul, in: (a: From("uv"), b: Const(4.0)), at: (100, 0)),
        (id: "stripes", op: Fract, in: (x: From("scaled")), at: (200, 0)),
        (id: "mask", op: Swizzle("x"), in: (v: From("stripes")), at: (300, 0)),
        (id: "rad", op: LightInput("radiance"), at: (300, 100)),
        (id: "lit", op: Mul, in: (a: From("rad"), b: From("mask")), at: (400, 0)),
        (id: "lo", op: LightOutput, in: (radiance: From("lit")), at: (500, 0)),
        (id: "out", op: SurfaceOutput, at: (500, 100)),
    ],
)
"#;

#[test]
fn the_stage_error_of_a_surface_value_in_a_light_chain_is_fixed_by_routing_it_through_custom() {
    let g = parse(ROUTED).unwrap();
    let lib = lib();
    let store = GraphStore::new();
    let opts = opts("routed");
    // The error names the producer, with the fix in its help.
    let c = compile(&g, &lib, &opts);
    let d = c.errors().next().expect("an error");
    assert_eq!(d.code, "graph::stage");
    assert_eq!(d.node.as_deref(), Some("uv"));
    assert!(d.help.as_deref().unwrap().contains("SurfaceOutput.custom"));
    // The fix: `uv` (a `vec2`) is padded to `custom`, read back and cut.
    let fixed = prism_nodes::route_through_custom(&g, &lib, &store, "uv").unwrap();
    let c = compile(&fixed, &lib, &opts);
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g3/routed.wesl", &c.wesl);
    assert!(
        c.wesl
            .contains("s.custom = vec4<f32>(vec3<f32>(in.uv, 0.0), 0.0);"),
        "{}",
        c.wesl
    );
    assert!(c.wesl.contains("s.custom.xy"), "{}", c.wesl);
    // What cannot be fixed says why.
    let again = prism_nodes::route_through_custom(&fixed, &lib, &store, "uv");
    assert!(
        matches!(
            again,
            Err(prism_nodes::FixError::NoLightChain | prism_nodes::FixError::CustomInUse)
        ),
        "{again:?}"
    );
    assert!(matches!(
        prism_nodes::route_through_custom(&g, &lib, &store, "nope"),
        Err(prism_nodes::FixError::NoNode(_))
    ));
}

#[test]
fn a_node_both_chains_read_cannot_be_routed_and_says_which() {
    let mut g = parse(ROUTED).unwrap();
    // `scaled` feeds the surface chain too.
    let out = g.nodes.iter_mut().find(|n| n.id == "out").unwrap();
    out.inputs.set("roughness", prism_nodes::Wire::from("mask"));
    let r = prism_nodes::route_through_custom(&g, &lib(), &GraphStore::new(), "uv");
    assert_eq!(r, Err(prism_nodes::FixError::Shared("scaled".into())));
}

#[test]
fn node_types_lists_the_outputs_of_every_node() {
    let g = parse(ROUTED).unwrap();
    let t = prism_nodes::node_types(&g, &lib(), &GraphStore::new());
    assert_eq!(t["uv"], [("out".to_string(), prism_nodes::Ty::VEC2)]);
    assert_eq!(t["lit"][0].1, prism_nodes::Ty::VEC3);
    assert!(!t.contains_key("lo"));
}

// ---------------------------------------------------------------------------
// The preview
// ---------------------------------------------------------------------------

fn preview(name: &str, node: &str) -> Compiled {
    let g = graph(&format!("g3/{name}.pgraph"));
    compile(
        &g,
        &lib(),
        &CompileOptions {
            path: format!("materials/{name}.pgraph"),
            mode: Mode::PreviewNode(node.to_string()),
            store: store(),
            ..Default::default()
        },
    )
}

#[test]
fn a_preview_synthesises_the_light_and_the_surface() {
    let c = preview("toon_chain", "steps");
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g3/preview_toon_chain.wesl", &c.wesl);
    // One fixed directional light and the sphere's normal; no `light()` of its own.
    assert!(
        c.wesl
            .contains("l.L = normalize(vec3<f32>(0.5, 0.8, 0.4));")
    );
    assert!(c.wesl.contains("l.N = normalize(in.world_normal);"));
    assert!(!c.wesl.contains("fn light("));
    assert!(c.wesl.contains("s.emissive = vec3<f32>(toon_steps("));
    // The surface chain is still the graph's.
    assert!(
        c.wesl
            .contains("s.base_color = toon_chain::params.tint.rgb;")
    );

    // An ambient node, a node of a shared light graph, and a light graph on its own.
    let c = preview("ambient_chain", "blend");
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g3/preview_ambient_chain.wesl", &c.wesl);
    assert!(c.wesl.contains("var a: AmbientInput;"));
    let c = preview("toon_a", "ndl");
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g3/preview_toon_a.wesl", &c.wesl);
    let g = graph("g3/lights/toon.pgraph");
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/lights/toon.pgraph".into(),
            mode: Mode::PreviewNode("steps".into()),
            store: store(),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g3/lights/preview_toon.wesl", &c.wesl);
    assert!(c.wesl.contains("fn surface(in: SurfaceInput) -> Surface {"));
}

#[test]
fn a_surface_node_previews_on_its_own_and_a_missing_one_is_an_error() {
    // Since G7 a node of the surface chain previews too (its value in `emissive`, no light).
    let c = preview("toon_chain", "tint");
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert!(
        c.wesl.contains("s.emissive = toon_chain::params.tint.xyz;"),
        "{}",
        c.wesl
    );
    assert!(!c.wesl.contains("var l: LightInput"), "{}", c.wesl);
    // An output node has no value to show, and a node that does not exist is not there.
    let c = preview("toon_chain", "out");
    let d = c.errors().next().expect("an error");
    assert!(d.message.contains("no preview"), "{d}");
    let c = preview("toon_chain", "nope");
    assert!(!c.ok());
}

// ---------------------------------------------------------------------------
// The example assets (`graph_toon`, `graph_lights`)
// ---------------------------------------------------------------------------

fn example_path(rel: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bevy_prism/assets")
        .join(rel)
}

fn example(rel: &str) -> String {
    let p = example_path(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const EXAMPLE_LIGHTS: &[&str] = &[
    "materials/graph_toon/lights/toon.pgraph",
    "materials/graph_lights/lights/painterly.pgraph",
    "materials/graph_lights/lights/rim_standard.pgraph",
    "materials/graph_lights/lights/standard.pgraph",
];

const EXAMPLE_MATERIALS: &[&str] = &[
    "materials/graph_toon/toon_model.pgraph",
    "materials/graph_toon/toon_hand.pgraph",
    "materials/graph_toon/toon_nodes.pgraph",
    "materials/graph_toon/toon_stripes.pgraph",
    "materials/graph_lights/painterly.pgraph",
    "materials/graph_lights/rim.pgraph",
    "materials/graph_lights/lit_graph.pgraph",
    "materials/graph_lights/lit_ref.pgraph",
    // Session G4: per-entity values, a cube texture and an enum switch (`graph_data`).
    "materials/graph_data/glaze.pgraph",
];

fn example_store() -> GraphStore {
    let mut s = GraphStore::new();
    for p in EXAMPLE_LIGHTS {
        s.insert(p, parse(&example(p)).unwrap_or_else(|e| panic!("{p}: {e}")));
    }
    let m = "materials/graph_toon/toon_light.wesl";
    s.insert_light_module(light_module(m, &example(m)).unwrap());
    s
}

/// The example graphs are canonical, compile with no diagnostic, and their text is a golden
/// (`golden/g3/examples/`), which is what `graph_toon` and `graph_lights` draw.
#[test]
fn the_example_graphs_are_canonical_and_compile() {
    let store = example_store();
    for p in EXAMPLE_LIGHTS.iter().chain(EXAMPLE_MATERIALS) {
        let text = example(p);
        let g = parse(&text).unwrap_or_else(|e| panic!("{p}: {e}"));
        let canonical = prism_nodes::write(&g);
        if update() {
            std::fs::write(example_path(p), &canonical).unwrap();
        } else {
            assert_eq!(
                text, canonical,
                "{p} is not in canonical form (PRISM_UPDATE_GOLDEN=1)"
            );
        }
        let c = compile(
            &g,
            &lib(),
            &CompileOptions {
                path: p.to_string(),
                store: store.clone(),
                ..Default::default()
            },
        );
        assert!(c.ok(), "{p}: {:#?}", c.diagnostics);
        assert!(c.diagnostics.is_empty(), "{p}: {:?}", c.diagnostics);
        let name = p
            .trim_start_matches("materials/")
            .replace('/', "_")
            .replace(".pgraph", ".wesl");
        assert_golden(&format!("g3/examples/{name}"), &c.wesl);
    }
}

/// The hand-written toon light and the toon light authored as nodes are the same expression
/// (that is what lets `graph_toon` compare their pixels at 0/255).
#[test]
fn the_toon_light_as_nodes_is_the_hand_written_one() {
    let store = example_store();
    let g = parse(&example("materials/graph_toon/toon_nodes.pgraph")).unwrap();
    let nodes = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/graph_toon/toon_nodes.pgraph".into(),
            store,
            ..Default::default()
        },
    );
    let light = |wesl: &str| -> String {
        let start = wesl.find("fn light(").expect("a light()");
        wesl[start..wesl[start..].find("\n}").unwrap() + start + 2].to_string()
    };
    let hand = example("materials/graph_toon/toon_light.wesl");
    let norm = |s: String| {
        s.replace("toon_nodes::", "M::")
            .replace("toon_hand::", "M::")
            .replace("toon_steps_2", "steps")
    };
    assert_eq!(norm(light(&nodes.wesl)), norm(light(&hand)));
}
