//! The post and particle targets (proposal §3.4, session G8): text goldens of the example graphs
//! (each also composes and validates with naga in `prism_asset/tests/graph_targets.rs`), the
//! errors of every class the session adds, and the requirements check.

mod common;

use common::*;
use prism_nodes::{CompileOptions, Compiled, Graph, compile, parse};

/// The example graphs by the asset path they are loaded with.
const EXAMPLES: &[(&str, &str)] = &[
    ("post/vignette_graph.pgraph", "post_vignette_graph"),
    ("vfx/graph_embers.pgraph", "vfx_graph_embers"),
];

fn asset(path: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bevy_prism/assets")
        .join(path);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn compile_asset(path: &str) -> (Graph, Compiled) {
    let g = parse(&asset(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: path.to_string(),
            ..Default::default()
        },
    );
    (g, c)
}

#[test]
fn the_example_graphs_are_canonical_and_golden() {
    for (path, name) in EXAMPLES {
        let (g, c) = compile_asset(path);
        // `PRISM_UPDATE_GOLDEN=1` also rewrites the example graph in canonical form.
        if update() {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../bevy_prism/assets")
                .join(path);
            std::fs::write(p, prism_nodes::write(&g)).unwrap();
        }
        let text = asset(path);
        assert_eq!(prism_nodes::write(&g), text, "{path} is not canonical");
        assert!(c.ok(), "{path}: {:?}", c.diagnostics);
        assert_golden(&format!("g8/{name}.wesl"), &c.wesl);
    }
}

// ---------------------------------------------------------------------------
// The host check (requirements, properties, layouts)
// ---------------------------------------------------------------------------

use prism_nodes::{HostKind, HostLayout, HostParam, HostSchema, Ty, host};

/// A post effect `fog_cut` that reads the depth of the prepass (a graph of two nodes plus the
/// output).
const DEPTH_GRAPH: &str = r#"Graph(
    version: 1, kind: Post, contract: "post@1", name: "fog_cut", host: "fog_cut",
    properties: [Param(name: "strength", ty: F32, default: 1.0)],
    nodes: [
        (id: "frag", op: Input("frag_coord")),
        (id: "depth", op: Call("bevy_prism::scene::depth_linear"), in: (frag: From("frag"))),
        (id: "src", op: Input("color")),
        (id: "k", op: Mul, in: (a: From("depth"), b: Const(0.1))),
        (id: "shade", op: Mul, in: (a: From("src"), b: From("k"))),
        (id: "out", op: PostOutput, in: (color: From("shade"))),
    ],
)"#;

fn fog_host(reads: &[&str]) -> HostSchema {
    let mut h = HostSchema::new(HostKind::Post, "fog_cut", "game::FogCut");
    h.params.push(HostParam {
        name: "strength".into(),
        ty: Ty::F32,
        range: None,
    });
    h.reads = reads.iter().map(|s| s.to_string()).collect();
    h
}

#[test]
fn a_post_graph_needs_the_reads_its_nodes_require() {
    let g = parse(DEPTH_GRAPH).unwrap();
    let c = compile(&g, &lib(), &opts("fog_cut"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    // The compile collects what the nodes need.
    assert_eq!(
        c.requirements,
        vec![prism_nodes::Requirement::Reads("depth".into())]
    );
    // The host without `reads(depth)`: one error, on the node that reads it.
    let errors = host::check(&g, &lib(), &fog_host(&[]));
    assert_eq!(errors.len(), 1, "{errors:?}");
    let e = &errors[0];
    assert_eq!(e.code, "graph::contract");
    assert_eq!(e.node.as_deref(), Some("depth"));
    assert!(
        e.message.contains("reads the prepass depth"),
        "{}",
        e.message
    );
    assert!(e.help.as_deref().unwrap().contains("reads(depth)"));
    // Covered: nothing to say. Extra reads the graph does not use are fine.
    assert!(host::check(&g, &lib(), &fog_host(&["depth"])).is_empty());
    assert!(host::check(&g, &lib(), &fog_host(&["depth", "normal"])).is_empty());
}

#[test]
fn the_host_check_names_a_property_the_rust_type_lacks_or_types_differently() {
    let mut g = parse(DEPTH_GRAPH).unwrap();
    // A typo, and a type that differs.
    g.properties.push(prism_nodes::Property::Param {
        name: "strenght".into(),
        ty: Ty::F32,
        default: prism_nodes::Lit::F32(0.0),
        ui: None,
        src: Default::default(),
    });
    g.properties[0] = prism_nodes::Property::Param {
        name: "strength".into(),
        ty: Ty::VEC3,
        default: prism_nodes::Lit::Vec(vec![0.0; 3]),
        ui: None,
        src: Default::default(),
    };
    let errors = host::check(&g, &lib(), &fog_host(&["depth"]));
    let messages: Vec<&str> = errors.iter().map(|d| d.message.as_str()).collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("`strength` as `Vec3`") && m.contains("has a `F32`")),
        "{messages:?}"
    );
    let typo = errors
        .iter()
        .find(|d| d.message.contains("`strenght`"))
        .unwrap();
    assert!(
        typo.help
            .as_deref()
            .unwrap()
            .contains("did you mean `strength`")
    );
    // A kind that is not the host's.
    let mut particle = fog_host(&[]);
    particle.kind = HostKind::Particle;
    let e = host::check(&parse(DEPTH_GRAPH).unwrap(), &lib(), &particle);
    assert_eq!(e.len(), 1);
    assert!(e[0].message.contains("`kind: Post`") && e[0].message.contains("ParticleModule"));
}

const EMBER_GRAPH: &str = r#"Graph(
    version: 1,
    kind: Particle(layout: "prism_generated::ember::Ember", attributes: [(name: "pos", ty: Vec3), (name: "heat", ty: F32)]),
    contract: "particle@1", name: "embers", host: "embers",
    nodes: [
        (id: "spawn", op: SpawnOutput, in: (heat: Const(1.0))),
        (id: "cool", op: Mul, in: (a: Const(0.5), b: From("t"))),
        (id: "t", op: Input("life01")),
        (id: "update", op: UpdateOutput, in: (heat: From("cool"))),
    ],
)"#;

fn ember_host(attributes: &[(&str, Ty)]) -> HostSchema {
    let mut h = HostSchema::new(HostKind::Particle, "embers", "game::Embers");
    h.layout = Some(HostLayout {
        path: "prism_generated::ember::Ember".into(),
        attributes: attributes
            .iter()
            .map(|(n, t)| (n.to_string(), *t))
            .collect(),
    });
    h
}

#[test]
fn a_particle_graph_is_checked_against_the_layout_of_its_host() {
    let g = parse(EMBER_GRAPH).unwrap();
    let c = compile(&g, &lib(), &opts("embers"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(
        c.wesl
            .contains("import prism_generated::ember::{Ember, SpawnInput, UpdateInput, life01};")
    );
    assert!(
        c.wesl.contains("p.heat = 1.0;") && c.wesl.contains("q.heat = 0.5 * life01(p);"),
        "{}",
        c.wesl
    );
    // The layout has the attribute: clean.
    let ok = ember_host(&[("pos", Ty::VEC3), ("heat", Ty::F32)]);
    assert!(host::check(&g, &lib(), &ok).is_empty());
    // The Rust type lacks `heat`: an error on each node that writes it, naming the port.
    let lacks = ember_host(&[("pos", Ty::VEC3)]);
    let errors = host::check(&g, &lib(), &lacks);
    assert_eq!(errors.len(), 2, "{errors:?}");
    for e in &errors {
        assert!(e.message.contains("no attribute `heat`"), "{}", e.message);
        assert_eq!(e.port.as_deref(), Some("heat"));
    }
    let nodes: Vec<&str> = errors.iter().filter_map(|e| e.node.as_deref()).collect();
    assert_eq!(nodes, ["spawn", "update"]);
    // A different type, and another layout.
    let typed = ember_host(&[("pos", Ty::VEC3), ("heat", Ty::VEC4)]);
    assert!(
        host::check(&g, &lib(), &typed)[0]
            .message
            .contains("declared `F32`")
    );
    let mut other = ok.clone();
    other.layout.as_mut().unwrap().path = "bevy_prism::vfx::Particle".into();
    let e = host::check(&g, &lib(), &other);
    assert!(e[0].message.contains("writes for the layout"), "{e:?}");
}

#[test]
fn fill_declares_what_the_host_offers() {
    let mut host = ember_host(&[("pos", Ty::VEC3), ("heat", Ty::F32)]);
    host.params.push(HostParam {
        name: "lift".into(),
        ty: Ty::F32,
        range: Some((0.0, 5.0)),
    });
    host.curves.push(("size_over_life".into(), Ty::F32));
    host.gradients.push("color_over_life".into());
    let mut g = prism_nodes::Graph::new("embers", prism_nodes::Kind::particle());
    g.host = Some("embers".into());
    let added = host.fill(&mut g);
    assert_eq!(
        added,
        3 + 2 + 1,
        "three properties, two attributes, the layout"
    );
    assert!(g.property("lift").is_some() && g.property("size_over_life").is_some());
    assert_eq!(
        g.kind.particle_layout().unwrap(),
        ("prism_generated::ember".to_string(), "Ember".to_string())
    );
    // The palette of the filled graph lists the host's fields.
    let items = prism_nodes::edit::palette_items(&g, &lib(), &prism_nodes::GraphStore::new());
    let keys: Vec<&str> = items.iter().map(|i| i.key.as_str()).collect();
    for want in [
        "attribute:heat",
        "curve:size_over_life",
        "gradient:color_over_life",
        "prop:lift",
        "player_param:lift",
        "op:SpawnOutput",
    ] {
        assert!(keys.contains(&want), "{want} is not in {keys:?}");
    }
    // Filling twice adds nothing.
    assert_eq!(host.fill(&mut g), 0);
}

#[test]
fn nodes_of_another_kind_are_errors_that_name_the_node() {
    let post = |nodes: &str| {
        format!(
            "Graph(version: 1, kind: Post, contract: \"post@1\", name: \"x\", host: \"x\", nodes: [{nodes}])"
        )
    };
    let errors = |text: String| {
        let g = parse(&text).unwrap();
        compile(&g, &lib(), &opts("x")).diagnostics
    };
    // A surface node in a post graph.
    let d = errors(post(
        r#"(id: "a", op: SurfaceOutput), (id: "out", op: PostOutput)"#,
    ));
    assert!(
        d.iter()
            .any(|d| d.code == "graph::contract" && d.node.as_deref() == Some("a")),
        "{d:?}"
    );
    // A particle node in a post graph, and a post node in a surface graph.
    let d = errors(post(
        r#"(id: "a", op: Attribute("pos")), (id: "out", op: PostOutput)"#,
    ));
    assert!(d.iter().any(|d| d.node.as_deref() == Some("a")), "{d:?}");
    let g = parse(r#"Graph(version: 1, kind: Surface, name: "s", nodes: [(id: "p", op: PostOutput), (id: "out", op: SurfaceOutput)])"#).unwrap();
    let d = compile(&g, &lib(), &opts("s")).diagnostics;
    assert!(
        d.iter().any(|d| d.node.as_deref() == Some("p")
            && d.message.contains("belongs to a post or a particle graph")),
        "{d:?}"
    );
    // An input that `post()` does not have, and a surface-only node.
    let d = errors(post(
        r#"(id: "v", op: Input("view_dir")), (id: "out", op: PostOutput, in: (color: From("v")))"#,
    ));
    assert!(
        d.iter()
            .any(|d| d.code == "graph::input" && d.node.as_deref() == Some("v")),
        "{d:?}"
    );
    let d = errors(post(
        r#"(id: "v", op: ScreenPosition), (id: "w", op: Swizzle("xyxy"), in: (v: From("v"))), (id: "out", op: PostOutput, in: (color: From("w")))"#,
    ));
    assert!(
        d.iter()
            .any(|d| d.code == "graph::stage" && d.node.as_deref() == Some("v")),
        "{d:?}"
    );
    // No host: a graph that cannot be a material either.
    let g = parse(r#"Graph(version: 1, kind: Post, contract: "post@1", name: "x", nodes: [(id: "out", op: PostOutput)])"#).unwrap();
    let d = compile(&g, &lib(), &opts("x")).diagnostics;
    assert!(
        d.iter().any(|d| d.message.contains("needs a host")),
        "{d:?}"
    );
}

#[test]
fn particle_graphs_keep_the_hooks_apart() {
    let g = |nodes: &str| {
        format!(
            "Graph(version: 1, kind: Particle(attributes: [(name: \"vel\", ty: Vec3), (name: \"size\", ty: F32)]), contract: \"particle@1\", name: \"m\", host: \"m\", properties: [Param(name: \"k\", ty: F32, default: 1.0), Curve(name: \"c\", ty: F32), Gradient(name: \"g\")], nodes: [{nodes}])"
        )
    };
    let diags = |nodes: &str| {
        let g = parse(&g(nodes)).unwrap();
        compile(&g, &lib(), &opts("m")).diagnostics
    };
    // `emit_normal` only exists in `spawn()`; the same node in `update()` is a stage error.
    let d = diags(
        r#"(id: "n", op: Input("emit_normal")), (id: "s", op: SpawnOutput, in: (vel: From("n"))), (id: "u", op: UpdateOutput, in: (vel: From("n")))"#,
    );
    let e = d
        .iter()
        .find(|d| d.code == "graph::stage")
        .unwrap_or_else(|| panic!("{d:?}"));
    assert_eq!(e.node.as_deref(), Some("n"));
    assert!(
        e.message.contains("`spawn()`") && e.message.contains("`update()`"),
        "{}",
        e.message
    );
    // A texture sample with implicit derivatives and a scene read have no place in a compute hook.
    let d = diags(
        r#"(id: "f", op: Call("bevy_prism::scene::depth_linear"), in: (frag: Const((0.0, 0.0, 0.0, 0.0)))), (id: "s", op: SpawnOutput, in: (size: From("f"))), (id: "u", op: UpdateOutput)"#,
    );
    assert!(
        d.iter()
            .any(|d| d.code == "graph::stage" && d.node.as_deref() == Some("f")),
        "{d:?}"
    );
    // A curve is read through `Curve`, not `Property`.
    let d = diags(
        r#"(id: "c", op: Property("c")), (id: "s", op: SpawnOutput, in: (size: From("c"))), (id: "u", op: UpdateOutput)"#,
    );
    assert!(
        d.iter().any(|d| d.message.contains("a curve")
            && d.help.as_deref().unwrap().contains("Curve(\"c\")")),
        "{d:?}"
    );
    // An undeclared attribute, and a curve that does not exist.
    let d = diags(
        r#"(id: "a", op: Attribute("colour")), (id: "s", op: SpawnOutput, in: (size: From("a"))), (id: "u", op: UpdateOutput)"#,
    );
    assert!(
        d.iter()
            .any(|d| d.message.contains("no attribute `colour`")),
        "{d:?}"
    );
    let d = diags(
        r#"(id: "k", op: Curve("nope"), in: (t: Const(0.5))), (id: "s", op: SpawnOutput, in: (size: From("k"))), (id: "u", op: UpdateOutput)"#,
    );
    assert!(
        d.iter().any(|d| d.message.contains("no curve `nope`")),
        "{d:?}"
    );
    // One of each output.
    let d = diags(r#"(id: "s", op: SpawnOutput)"#);
    assert!(
        d.iter()
            .any(|d| d.message.contains("exactly one `UpdateOutput`")),
        "{d:?}"
    );
}

#[test]
fn the_generated_text_parses() {
    // The text of both examples is WESL a parser reads (the GPU tests compose and validate them
    // with naga against the real contracts).
    for (path, _) in EXAMPLES {
        let (_, c) = compile_asset(path);
        c.wesl
            .parse::<wgsl_parse::syntax::TranslationUnit>()
            .unwrap_or_else(|e| panic!("{path}: {e}\n{}", c.wesl));
    }
}
