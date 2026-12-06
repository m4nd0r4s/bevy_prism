//! Export (proposal §4.3, session G9): "Convert to code" for every kind and "Publish as node".
//!
//! - the rock graph (`bevy_prism/assets/materials/rock_graph.pgraph`, the acceptance of §4.5) is
//!   canonical, compiles, and its export is a text golden (the exported file is also the asset
//!   the example and the GPU test load as `RockExported`);
//! - the Rust snippet of every kind is a golden;
//! - "Publish as node" writes a function that the scanner reads back as the same node.
//!
//! `PRISM_UPDATE_GOLDEN=1` rewrites the goldens, the canonical graphs and the exported asset.

mod common;

use common::*;
use prism_nodes::{
    ExportOptions, Graph, GraphStore, Kind, NodeLibrary, compile, export, parse, publish_node,
};
use std::path::{Path, PathBuf};

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../bevy_prism/assets")
}

fn asset(path: &str) -> String {
    let p = assets().join(path);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn graph_of(path: &str) -> Graph {
    parse(&asset(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

const ROCK: &str = "materials/rock_graph.pgraph";
const WET: &str = "materials/lib/wet_grade.pgraph";

fn store() -> GraphStore {
    let mut s = GraphStore::new();
    s.insert(WET, graph_of(WET));
    s
}

fn options(path: &str, name: Option<&str>) -> ExportOptions {
    ExportOptions {
        path: path.to_string(),
        name: name.map(String::from),
        store: store(),
    }
}

/// Writes `text` over the asset when `PRISM_UPDATE_GOLDEN=1`, else requires it to be equal.
fn assert_asset(path: &str, text: &str) {
    let p = assets().join(path);
    if update() {
        if std::fs::read_to_string(&p).ok().as_deref() != Some(text) {
            std::fs::write(&p, text).unwrap();
            println!("updated {path}");
        }
        return;
    }
    assert_eq!(
        std::fs::read_to_string(&p).unwrap_or_default(),
        text,
        "{path} is out of date (PRISM_UPDATE_GOLDEN=1 rewrites it)"
    );
}

#[test]
fn the_rock_graphs_are_canonical_and_the_host_is_the_same_graph() {
    for path in [ROCK, "materials/rock_host.pgraph", WET] {
        let g = graph_of(path);
        assert_asset(path, &prism_nodes::write(&g));
    }
    let (rock, host) = (graph_of(ROCK), graph_of("materials/rock_host.pgraph"));
    // Same nodes and properties; only the name and who owns the layout differ.
    assert_eq!(rock.nodes.len(), host.nodes.len());
    for (a, b) in rock.nodes.iter().zip(&host.nodes) {
        assert_eq!((&a.id, &a.op, &a.inputs), (&b.id, &b.op, &b.inputs));
    }
    assert_eq!(rock.properties.len(), host.properties.len());
    assert_eq!(rock.settings, host.settings);
    assert_eq!(host.host.as_deref(), Some("rock_host"));
    assert!(
        (60..=80).contains(&rock.nodes.len()),
        "the acceptance graph is 60 to 80 nodes, it has {}",
        rock.nodes.len()
    );
}

#[test]
fn the_rock_compiles_and_exports() {
    let lib = lib();
    let g = graph_of(ROCK);
    let c = compile(
        &g,
        &lib,
        &prism_nodes::CompileOptions {
            path: ROCK.to_string(),
            store: store(),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g9/rock_graph.wesl", &c.wesl);
    // The module `rock_exported` is the one the typed `RockExported` of the example generates.
    let e = export(&g, &lib, &options(ROCK, Some("rock_exported"))).unwrap();
    assert_eq!(e.wesl_file, "rock_exported.wesl");
    assert!(
        e.wesl
            .starts_with("// Exported from materials/rock_graph.pgraph. This file is yours now;")
    );
    assert!(e.wesl.contains("prism_generated::rock_exported"));
    assert_golden("g9/rock_exported.wesl", &e.wesl);
    assert_golden("g9/rock_exported.rs.txt", &e.rust);
    assert_asset("materials/rock_exported.wesl", &e.wesl);
    // The default name is the graph's: the text only differs by it and the header.
    let d = export(&g, &lib, &options(ROCK, None)).unwrap();
    assert_eq!(d.name, "rock_graph");
    assert!(d.wesl.contains("import prism_generated::rock_graph;"));
    assert_eq!(d.wesl_file, "rock_graph.wesl");
    // The same graph exported twice is the same text.
    assert_eq!(
        export(&g, &lib, &options(ROCK, Some("rock_exported")))
            .unwrap()
            .wesl,
        e.wesl
    );
}

/// The water graph of `graph_water` (a vertex chain with a `Varying`, the scene depth and colour
/// nodes, `reads_scene_color`) compiles, its subgraph is a function, and what it asks of the
/// camera is collected as requirements. The canonical form is the file's.
#[test]
fn the_water_graph_compiles_and_asks_for_the_scene() {
    let path = "materials/graph_water.pgraph";
    let g = graph_of(path);
    assert_asset(path, &prism_nodes::write(&g));
    let mut s = GraphStore::new();
    s.insert(
        "materials/lib/wave.pgraph",
        graph_of("materials/lib/wave.pgraph"),
    );
    assert_asset(
        "materials/lib/wave.pgraph",
        &prism_nodes::write(&graph_of("materials/lib/wave.pgraph")),
    );
    let c = compile(
        &g,
        &lib(),
        &prism_nodes::CompileOptions {
            path: path.to_string(),
            store: s,
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g9/graph_water.wesl", &c.wesl);
    for want in ["fn vertex(", "struct Varyings", "fn wave(", "scene::"] {
        assert!(c.wesl.contains(want), "missing `{want}` in\n{}", c.wesl);
    }
    assert!(
        c.requirements
            .contains(&prism_nodes::Requirement::Reads("depth".into()))
    );
    assert!(
        c.requirements
            .contains(&prism_nodes::Requirement::Reads("color".into()))
    );
    assert!(g.settings.reads_scene_color);
}

#[test]
fn a_graph_that_does_not_compile_exports_nothing() {
    let g = parse(
        r#"Graph(version: 1, kind: Surface, name: "bad", nodes: [
            (id: "a", op: Add, in: (a: From("b"), b: Const(1.0))),
            (id: "b", op: Add, in: (a: From("a"), b: Const(1.0))),
            (id: "out", op: SurfaceOutput, in: (roughness: From("a"))),
        ])"#,
    )
    .unwrap();
    let err = export(&g, &lib(), &options("materials/bad.pgraph", None)).unwrap_err();
    assert!(err.iter().any(|d| d.is_error()), "{err:?}");
}

#[test]
fn the_snippets_of_every_kind() {
    let lib = lib();
    let cases: &[(&str, &str, &str)] = &[
        (
            "post/vignette_graph.pgraph",
            "g9/post_vignette_graph.rs.txt",
            "post",
        ),
        (
            "vfx/graph_embers.pgraph",
            "g9/vfx_graph_embers.rs.txt",
            "particle",
        ),
        (
            "materials/graph_toon/lights/toon.pgraph",
            "g9/light_toon.rs.txt",
            "light",
        ),
        (WET, "g9/subgraph_wet_grade.rs.txt", "subgraph"),
        (
            "materials/moss_stone.pgraph",
            "g9/surface_moss_stone.rs.txt",
            "surface",
        ),
    ];
    for (path, golden, what) in cases {
        let g = graph_of(path);
        let e = export(&g, &lib, &options(path, None)).unwrap_or_else(|d| panic!("{path}: {d:?}"));
        assert!(e.wesl.starts_with("// Exported from"), "{what}");
        assert_golden(golden, &e.rust);
        assert_golden(&golden.replace(".rs.txt", ".wesl"), &e.wesl);
    }
}

#[test]
fn the_derive_attributes_follow_the_settings() {
    let g = parse(
        r#"Graph(version: 1, kind: Surface, name: "glass2", settings: (model: Toon, blend: Masked(0.5),
            cull: None, double_sided: true, prepass: false, shadows: false, oit: false, reads_scene_color: true,
            render_method: Forward, sort_bias: 2.0),
          properties: [
            Param(name: "tint", ty: Color, default: Rgba(1.0, 0.5, 0.25, 1.0)),
            Param(name: "gain", ty: F32, default: 0.5, ui: Range(0.0, 2.0)),
            Param(name: "dir", ty: Vec3, default: (0.0, 1.0, 0.0)),
            Texture(name: "env", dim: Cube),
            Variant(name: "fancy", ty: Bool, default: true),
            Variant(name: "quality", ty: U32, values: ["Low", "Medium", "High"], default: U32(1)),
            Instance(name: "wet", ty: F32, default: 0.0),
            Global(name: "weather", fields: [(name: "wind", ty: Vec3)]),
          ],
          nodes: [(id: "out", op: SurfaceOutput)])"#,
    )
    .unwrap();
    let e = export(
        &g,
        &lib(),
        &options("materials/glass2.pgraph", Some("glass_two")),
    )
    .unwrap();
    for want in [
        "struct GlassTwo {",
        "shader = \"materials/glass_two.wesl\"",
        "model = Toon",
        "blend = Masked(0.5)",
        "cull = None",
        "double_sided = true",
        "prepass = false",
        "shadows = false",
        "oit = false",
        "reads_scene_color = true",
        "render_method = Forward",
        "sort_bias = 2.0",
        "globals(Weather)",
        "#[param(range = 0.0..=2.0)]",
        "#[texture(dim = \"cube\")]",
        "#[instance]",
        "enum Quality {",
        "    #[default]\n    Medium,",
        "tint: LinearRgba::new(1.0, 0.5, 0.25, 1.0)",
        "dir: Vec3::new(0.0, 1.0, 0.0)",
        "app.add_surface_material::<GlassTwo>();",
    ] {
        assert!(e.rust.contains(want), "missing `{want}` in\n{}", e.rust);
    }
    // `GlassTwo` is `glass_two` for the derive: no `name = ".."` is needed.
    assert!(!e.rust.contains("name = \""), "{}", e.rust);
    // A name the derive cannot get back from the type is written.
    let odd = export(
        &g,
        &lib(),
        &options("materials/glass2.pgraph", Some("glass_2")),
    )
    .unwrap();
    assert!(odd.rust.contains("name = \"glass_2\""), "{}", odd.rust);
}

#[test]
fn publish_as_node_is_read_back_by_the_scanner() {
    let lib = lib();
    let g = graph_of(WET);
    let p = publish_node(&g, &lib, &options(WET, None)).unwrap();
    assert_eq!(p.function, "wet_grade");
    assert_eq!(p.file, "wet_grade.wesl");
    assert_golden("g9/publish_wet_grade.wesl", &p.wesl);
    // The module is a library module like any other: scan it and the node is there, with the
    // ports of the subgraph.
    let mut scanned = NodeLibrary::empty();
    let report = scanned
        .scan_module("package::nodes::wet_grade", &p.wesl, None)
        .unwrap();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    let sig = scanned
        .get("package::nodes::wet_grade::wet_grade")
        .expect("a node");
    let ins: Vec<_> = sig.inputs.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(ins, ["base", "roughness", "wet", "moss"]);
    let outs: Vec<_> = sig.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(outs, ["base", "roughness"]);
    assert_eq!(sig.meta.category, "Subgraphs");
    assert_eq!(sig.meta.title, "Wet Grade");

    // A texture input is one port, and a sampling body is fragment only.
    let masked = parse(
        r#"Graph(version: 1, kind: Subgraph(inputs: [(name: "mask", ty: Texture2d), (name: "uv", ty: Vec2)],
            outputs: [(name: "shade", ty: F32)]), name: "mask_shade", nodes: [
            (id: "m", op: SubInput("mask")), (id: "u", op: SubInput("uv")),
            (id: "s", op: SampleTexture2d, in: (tex: From("m"), uv: From("u"))),
            (id: "r", op: Swizzle("r"), in: (v: From("s"))),
            (id: "o", op: SubOutput("shade"), in: (v: From("r"))),
        ])"#,
    )
    .unwrap();
    let p = publish_node(
        &masked,
        &lib,
        &options("materials/lib/mask_shade.pgraph", None),
    )
    .unwrap();
    assert!(p.wesl.contains("/// @stage(fragment)"), "{}", p.wesl);
    assert!(p.wesl.contains("/// @out(shade)"), "{}", p.wesl);
    let mut scanned = NodeLibrary::empty();
    let report = scanned
        .scan_module("package::nodes::mask_shade", &p.wesl, None)
        .unwrap();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    let sig = scanned
        .get("package::nodes::mask_shade::mask_shade")
        .unwrap();
    assert_eq!(sig.inputs.len(), 2, "texture and sampler are one port");
    assert_eq!(sig.outputs[0].name, "shade");

    // Only a subgraph can be published.
    let err = publish_node(&graph_of(ROCK), &lib, &options(ROCK, None)).unwrap_err();
    assert!(err[0].message.contains("only a `Subgraph`"));
    assert!(matches!(graph_of(WET).kind, Kind::Subgraph { .. }));
}
