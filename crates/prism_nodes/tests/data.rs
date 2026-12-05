//! The data of a graph-owned material (proposal §2.3, §5; session G4): `Instance` and `Global`
//! properties, cube, 3D and 2D-array sampling, enum variants and `StaticSwitchEnum`, matrix
//! params, the feature settings and the file-stem name. `prism_asset/tests/graph_data.rs` composes
//! the golden with naga under every variant and draws it against its hand-written twin.

mod common;

use common::*;
use prism_nodes::{
    CompileOptions, Op, Property, Ty, code, compile, default_name, enum_flag, parse, write,
};

fn compile_g4(name: &str) -> (prism_nodes::Graph, prism_nodes::Compiled) {
    let g = graph(&format!("g4/{name}.pgraph"));
    let c = compile(&g, &lib(), &opts(name));
    (g, c)
}

#[test]
fn graph_data_golden() {
    let (_, c) = compile_g4("graph_data");
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    assert_golden("g4/graph_data.wesl", &c.wesl);
    for line in [
        "import bevy_prism::globals::dd_wind::dd_wind;",
        "import prism_generated::graph_data;",
        "graph_data::instance_at(in.tag).wetness",
        "graph_data::instance_at(in.tag).shade",
        "textureSample(graph_data::env, graph_data::env_sampler, in.world_normal)",
        "textureSample(graph_data::vol, graph_data::vol_sampler, vec3<f32>(",
        "textureSample(graph_data::layers, graph_data::layers_sampler, in.uv, 2)",
        "dd_wind.strength",
        "@if(QUALITY_LOW) {",
        "@if(QUALITY_MEDIUM) {",
    ] {
        assert!(c.wesl.contains(line), "missing `{line}` in\n{}", c.wesl);
    }
    // The layout the graph defines, in the order the properties are declared.
    let layout = c.layout.expect("a graph-owned layout");
    let names: Vec<&str> = layout.properties.iter().map(Property::name).collect();
    assert_eq!(
        names,
        [
            "tint", "env", "vol", "layers", "quality", "wetness", "shade", "dd_wind"
        ]
    );
}

#[test]
fn the_enum_switch_is_nested_static_switches() {
    let g = graph("g4/graph_data.pgraph");
    let d = prism_nodes::desugared(&g).expect("a graph with an enum switch");
    let switches: Vec<_> = d
        .nodes
        .iter()
        .filter_map(|n| match &n.op {
            Op::StaticSwitch(c) => Some((n.id.as_str(), c.as_str())),
            _ => None,
        })
        .collect();
    // The first variant keeps the node's id, the last variant is the `else`.
    assert_eq!(
        switches,
        [("metal", "QUALITY_LOW"), ("metal.1", "QUALITY_MEDIUM")]
    );
    assert!(
        !d.nodes
            .iter()
            .any(|n| matches!(n.op, Op::StaticSwitchEnum(_)))
    );
    assert_eq!(enum_flag("quality", "HighQuality"), "QUALITY_HIGH_QUALITY");
}

fn errors_of(src: &str) -> Vec<String> {
    let g = parse(src).unwrap_or_else(|e| panic!("{e}"));
    let c = compile(&g, &lib(), &opts("x"));
    c.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            format!(
                "{}: {}{}",
                d.code,
                d.message,
                d.help
                    .as_deref()
                    .map_or(String::new(), |h| format!(" ({h})"))
            )
        })
        .collect()
}

fn with_nodes(props: &str, nodes: &str) -> String {
    format!(
        "Graph(version: 1, kind: Surface, name: \"x\", host: None, settings: (model: Lit), properties: [{props}], nodes: [{nodes}])"
    )
}

#[test]
fn enum_switch_errors_name_the_variant() {
    let props = "Variant(name: \"q\", values: [\"Low\", \"High\"], default: Low)";
    let out = "(id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0))";
    let missing = errors_of(&with_nodes(
        props,
        &format!(
            "(id: \"s\", op: StaticSwitchEnum(\"q\"), in: (Low: Const(0.1)), at: (0, 0)), {out}"
        ),
    ));
    assert!(
        missing
            .iter()
            .any(|e| e.contains("the input `High` is not connected")),
        "{missing:?}"
    );
    let extra = errors_of(&with_nodes(
        props,
        &format!(
            "(id: \"s\", op: StaticSwitchEnum(\"q\"), in: (Low: Const(0.1), High: Const(0.2), Mid: Const(0.3)), at: (0, 0)), {out}"
        ),
    ));
    assert!(
        extra
            .iter()
            .any(|e| e.contains("has no input `Mid`") && e.contains("Low, High")),
        "{extra:?}"
    );
    let unknown = errors_of(&with_nodes(
        props,
        &format!(
            "(id: \"s\", op: StaticSwitchEnum(\"quality\"), in: (Low: Const(0.1), High: Const(0.2)), at: (0, 0)), {out}"
        ),
    ));
    assert!(
        unknown
            .iter()
            .any(|e| e.starts_with(code::PROPERTY) && e.contains("no enum variant `quality`")),
        "{unknown:?}"
    );
    let boolean = errors_of(&with_nodes(
        "Variant(name: \"q\", ty: Bool, default: true)",
        &format!(
            "(id: \"s\", op: StaticSwitchEnum(\"q\"), in: (a: Const(0.1)), at: (0, 0)), {out}"
        ),
    ));
    assert!(
        boolean.iter().any(|e| e.contains("not an enum variant")),
        "{boolean:?}"
    );
}

#[test]
fn a_two_variant_enum_is_one_switch_and_a_single_variant_a_reroute() {
    let out = "(id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0))";
    let g = parse(&with_nodes(
        "Variant(name: \"q\", values: [\"Low\", \"High\"], default: High)",
        &format!("(id: \"s\", op: StaticSwitchEnum(\"q\"), in: (Low: Const(0.1), High: Const(0.9)), at: (0, 0)), {out}"),
    ))
    .unwrap();
    let c = compile(&g, &lib(), &opts("x"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.wesl.contains("@if(Q_LOW) {"), "{}", c.wesl);
    assert!(c.wesl.contains("@if(!Q_LOW) {"), "{}", c.wesl);
    let g = parse(&with_nodes(
        "Variant(name: \"q\", values: [\"Only\"], default: Only)",
        &format!(
            "(id: \"s\", op: StaticSwitchEnum(\"q\"), in: (Only: Const(0.3)), at: (0, 0)), {out}"
        ),
    ))
    .unwrap();
    let c = compile(&g, &lib(), &opts("x"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.wesl.contains("s.roughness = 0.3;"), "{}", c.wesl);
}

#[test]
fn a_typo_in_a_variant_flag_is_found() {
    let g = parse(&with_nodes(
        "Variant(name: \"q\", values: [\"Low\", \"High\"], default: Low)",
        "(id: \"s\", op: StaticSwitch(\"Q_HIGHH\"), in: (on: Const(0.1), off: Const(0.2)), at: (0, 0)), (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"s\")), at: (0, 0))",
    ))
    .unwrap();
    let c = compile(&g, &lib(), &opts("x"));
    let d = c
        .diagnostics
        .iter()
        .find(|d| d.code == code::PROPERTY)
        .expect("a diagnostic");
    assert!(
        d.help.as_deref().is_some_and(|h| h.contains("Q_HIGH")),
        "{d:?}"
    );
}

#[test]
fn a_feature_port_without_its_feature_is_a_warning() {
    let (_, c) = compile_g4("no_feature");
    assert!(
        c.ok(),
        "a warning does not fail the compile: {:?}",
        c.diagnostics
    );
    let warnings: Vec<_> = c
        .diagnostics
        .iter()
        .map(|d| (d.port.clone().unwrap_or_default(), d.message.clone()))
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|(p, m)| p == "clearcoat" && m.contains("feature `clearcoat`"))
    );
    assert!(
        warnings
            .iter()
            .any(|(p, m)| p == "transmission" && m.contains("feature `transmission`"))
    );
    // With the features on, the warnings go.
    let g = parse(&read("g4/no_feature.pgraph").replace(
        "shadows: true)",
        "shadows: true, features: [clearcoat, transmission])",
    ))
    .unwrap();
    let c = compile(&g, &lib(), &opts("no_feature"));
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
}

#[test]
fn a_graph_without_a_name_is_named_after_its_file() {
    let g = graph("g4/unnamed.pgraph");
    assert_eq!(g.name, "");
    assert_eq!(default_name("materials/rock_wet.pgraph"), "rock_wet");
    assert_eq!(default_name("a/b/9 lives.pgraph"), "_9_lives");
    let c = compile(&g, &lib(), &opts("unnamed"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(
        c.wesl.contains("import prism_generated::unnamed;"),
        "{}",
        c.wesl
    );
    assert!(c.wesl.contains("unnamed::params.m"), "{}", c.wesl);
    assert_eq!(c.layout.expect("layout").name, "unnamed");
    // Writing a nameless graph does not invent one.
    assert!(!write(&g).contains("\n    name:"), "{}", write(&g));
}

#[test]
fn matrix_params_and_the_new_settings_round_trip() {
    let g = graph("g4/unnamed.pgraph");
    assert_eq!(
        g.property("m").map(|p| match p {
            Property::Param { ty, .. } => *ty,
            _ => Ty::BOOL,
        }),
        Some(Ty::Mat(4))
    );
    let s = &g.settings;
    assert!(!s.fog && !s.depth_write && !s.depth_test);
    assert_eq!(s.render_method, prism_nodes::RenderMethod::Forward);
    assert_eq!(s.sort_bias, 1.5);
    // Canonical: writing and reading again gives the same graph and the same bytes.
    let text = write(&g);
    let again = parse(&text).unwrap();
    assert_eq!(write(&again), text);
    assert!(text.contains("Mat4((1.0, 0.0, 0.0, 0.0)"), "{text}");
    assert!(text.contains("render_method: Forward"), "{text}");
    let d = graph("g4/graph_data.pgraph");
    let text = write(&d);
    assert!(text.contains("features: [clearcoat]"), "{text}");
    assert!(
        text.contains("values: [\"Low\", \"Medium\", \"High\"], default: Medium"),
        "{text}"
    );
    assert!(
        text.contains("fields: [(name: \"strength\", ty: F32)"),
        "{text}"
    );
    assert_eq!(write(&parse(&text).unwrap()), text);
    // A matrix goes through the compiler as a `mat4x4<f32>` and multiplies a vector.
    let c = compile(&g, &lib(), &opts("unnamed"));
    assert!(
        c.wesl.contains("unnamed::params.m * unnamed::params.tint"),
        "{}",
        c.wesl
    );
}

#[test]
fn format_errors_for_the_new_properties() {
    let bad = |props: &str| {
        parse(&with_nodes(props, ""))
            .map(|_| String::new())
            .unwrap_or_else(|e| e.to_string())
    };
    let e = bad("Variant(name: \"q\", values: [\"A\", \"A\"], default: A)");
    assert!(e.contains("declared twice"), "{e}");
    let e = bad("Variant(name: \"q\", values: [\"A\", \"B\"], default: C)");
    assert!(e.contains("not one of the values"), "{e}");
    let e = bad("Variant(name: \"q\", values: [], default: U32(0))");
    assert!(e.contains("at least one value"), "{e}");
    let e = bad("Variant(name: \"q\", ty: I32, values: [\"A\"], default: A)");
    assert!(e.contains("`ty: U32`"), "{e}");
    let e = bad("Global(name: \"w\", fields: [(name: \"t\", ty: Cube)])");
    assert!(!e.is_empty(), "{e}");
    let e = bad("Global(name: \"w\", fields: [(name: \"a\", ty: F32), (name: \"a\", ty: F32)])");
    assert!(e.contains("declared twice"), "{e}");
}

#[test]
fn a_global_needs_its_members() {
    let out = "(id: \"out\", op: SurfaceOutput, in: (roughness: From(\"w\", \"k\")), at: (0, 0))";
    let e = errors_of(&with_nodes(
        "Global(name: \"w\")",
        &format!("(id: \"w\", op: Property(\"w\"), at: (0, 0)), {out}"),
    ));
    assert!(e.iter().any(|e| e.contains("declares no members")), "{e:?}");
    // Two reads of one global import it once.
    let g = parse(&with_nodes(
        "Global(name: \"w\", fields: [(name: \"k\", ty: F32), (name: \"d\", ty: Vec2)])",
        "(id: \"w\", op: Property(\"w\"), at: (0, 0)), (id: \"a\", op: Mul, in: (a: From(\"w\", \"k\"), b: Const(2.0)), at: (0, 0)), (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"a\"), metallic: From(\"w\", \"k\"), anisotropy_dir: From(\"w\", \"d\")), at: (0, 0))",
    ))
    .unwrap();
    let c = compile(&g, &lib(), &opts("x"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert_eq!(
        c.wesl.matches("import bevy_prism::globals::w::w;").count(),
        1
    );
    assert!(c.wesl.contains("w.k * 2.0"), "{}", c.wesl);
}

#[test]
fn texture_samples_of_the_other_dimensions_follow_the_stage_rules() {
    let vertex = |op: &str, ports: &str, dim: &str| {
        format!(
            "Graph(version: 1, kind: Surface, name: \"x\", host: None, settings: (model: Lit), properties: [Texture(name: \"t\", dim: {dim})], nodes: [(id: \"t\", op: Property(\"t\"), at: (0, 0)), (id: \"s\", op: {op}, in: ({ports}), at: (0, 0)), (id: \"p\", op: Swizzle(\"xyz\"), in: (v: From(\"s\")), at: (0, 0)), (id: \"o\", op: VertexOutput, in: (world_position: From(\"p\")), at: (0, 0)), (id: \"so\", op: SurfaceOutput, at: (0, 0))])"
        )
    };
    for (op, ports, dim) in [
        (
            "SampleTextureCube",
            "tex: From(\"t\"), dir: Const((0.0, 1.0, 0.0))",
            "Cube",
        ),
        (
            "SampleTexture3d",
            "tex: From(\"t\"), uvw: Const((0.0, 1.0, 0.0))",
            "D3",
        ),
        (
            "SampleTexture2dArray",
            "tex: From(\"t\"), uv: Const((0.0, 1.0)), layer: Const(I32(1))",
            "D2Array",
        ),
    ] {
        let e = errors_of(&vertex(op, ports, dim));
        assert!(
            e.iter()
                .any(|e| e.contains("fragment-only") && e.contains(&format!("use `{op}Level`"))),
            "{op}: {e:?}"
        );
        // The `Level` form is allowed in the vertex chain.
        let ok = errors_of(&vertex(&format!("{op}Level"), ports, dim));
        assert!(ok.is_empty(), "{op}Level: {ok:?}");
    }
    // A texture of one dimension does not feed a sample of another.
    let e = errors_of(&vertex(
        "SampleTextureCube",
        "tex: From(\"t\"), dir: Const((0.0, 1.0, 0.0))",
        "D3",
    ));
    assert!(e.iter().any(|e| e.starts_with(code::TYPE)), "{e:?}");
}
