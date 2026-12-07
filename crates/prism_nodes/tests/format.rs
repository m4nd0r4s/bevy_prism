//! The `.pgraph` format (proposal §2.8, §4.5): the canonical writer, versioning, and errors with a
//! line and a "did you mean".

mod common;

use common::*;
use prism_nodes::migrate::Migration;
use prism_nodes::read::parse_with;
use prism_nodes::syntax::{Field, K};
use prism_nodes::{
    Blend, Comment, Cull, Graph, Group, Kind, LightRef, Lit, Model, Node, NormalSpace, Op,
    Property, SubPort, Ty, Ui, Wire, code, parse, write,
};

/// Parse then write of a canonical file is byte-identical, and the goldens are canonical.
#[test]
fn canonical_files_round_trip_byte_identical() {
    for name in GRAPHS {
        let text = read(&format!("{name}.pgraph"));
        let g = parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(write(&g), text, "{name} is not canonical");
        // And the other way: a written graph reads back equal.
        assert_eq!(parse(&write(&g)).unwrap(), g, "{name}");
    }
}

/// The proposal's §2.5 sample, with its `//` comments and hand alignment, reads; the first save
/// rewrites it in canonical form and the comments are gone.
#[test]
fn the_annotated_sample_loads_and_is_rewritten_canonically() {
    let annotated = read("sample/moss_stone_annotated.pgraph");
    assert!(annotated.contains("// Canonical form"));
    let g = parse(&annotated).unwrap();
    let canonical = write(&g);
    assert!(!canonical.contains("//"));
    assert_eq!(canonical, read("moss_stone.pgraph"));
    assert_eq!(g, graph("moss_stone.pgraph"));
}

/// The text of the sample, node by node: every node has the line it sits on.
#[test]
fn every_node_and_port_knows_its_line() {
    let text = read("moss_stone.pgraph");
    let g = parse(&text).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for n in &g.nodes {
        let l = lines[n.src.line as usize - 1];
        assert!(l.contains(&format!("id: \"{}\"", n.id)), "{}: {l}", n.id);
        for p in &n.inputs.0 {
            let l = lines[p.src.line as usize - 1];
            let at = p.src.col as usize - 1;
            assert!(
                l[at..].starts_with(&format!("{}: ", p.name)),
                "{} {}",
                n.id,
                p.name
            );
        }
    }
    for p in &g.properties {
        let l = lines[p.src().line as usize - 1];
        assert!(l.contains(&format!("name: \"{}\"", p.name())));
    }
}

/// One edit changes one line: moving a node changes only its line, connecting a wire changes
/// only the line of the node that receives it.
#[test]
fn one_edit_changes_one_line() {
    let before = read("moss_stone.pgraph");
    let mut g = parse(&before).unwrap();
    let changed = |g: &Graph| {
        let after = write(g);
        before
            .lines()
            .zip(after.lines())
            .filter(|(a, b)| a != b)
            .count()
            + before.lines().count().abs_diff(after.lines().count())
    };
    g.nodes.iter_mut().find(|n| n.id == "base").unwrap().at = (910.0, 95.5);
    assert_eq!(changed(&g), 1);
    let mut g = parse(&before).unwrap();
    g.nodes
        .iter_mut()
        .find(|n| n.id == "rough")
        .unwrap()
        .inputs
        .set("t", Wire::from("edge"));
    assert_eq!(changed(&g), 1);
    // Node order in the file does not matter to the writer.
    let mut g = parse(&before).unwrap();
    g.nodes.reverse();
    assert_eq!(write(&g), before);
}

#[test]
fn every_kind_of_value_round_trips() {
    let mut g = Graph::new("all", Kind::Surface);
    g.host = Some("rock".into());
    g.settings.model = Model::Toon;
    g.settings.blend = Blend::Masked(0.25);
    g.settings.cull = Cull::None;
    g.settings.double_sided = true;
    g.settings.oit = false;
    g.settings.reads_scene_color = true;
    g.settings.normal_space = NormalSpace::World;
    g.settings.light = Some(LightRef::Wesl("materials/toon_light.wesl".into()));
    g.properties = vec![
        Property::Param {
            name: "a".into(),
            ty: Ty::F32,
            default: Lit::F32(0.1),
            ui: Some(Ui::Range(0.0, 1.5)),
            src: Default::default(),
        },
        Property::Param {
            name: "n".into(),
            ty: Ty::U32,
            default: Lit::U32(8),
            ui: None,
            src: Default::default(),
        },
        Property::Param {
            name: "iv".into(),
            ty: Ty::Vec(3, prism_nodes::Scalar::I32),
            default: Lit::IVec(vec![1, -2, 3]),
            ui: None,
            src: Default::default(),
        },
        Property::Texture {
            name: "t".into(),
            dim: prism_nodes::Dim::Cube,
            optional: true,
            src: Default::default(),
        },
        Property::Variant {
            name: "v".into(),
            ty: Ty::U32,
            values: Vec::new(),
            default: Lit::U32(2),
            src: Default::default(),
        },
        Property::Instance {
            name: "w".into(),
            ty: Ty::F32,
            default: Lit::F32(0.0),
            src: Default::default(),
        },
        Property::Global {
            name: "wind".into(),
            fields: vec![("dir".into(), Ty::VEC2)],
            src: Default::default(),
        },
    ];
    let mut n = Node::new(
        "quoted \"id\"\n",
        Op::Expression("a * \"x\"".into(), Ty::F32),
    )
    .label("a label")
    .at(-3.5, 1e6);
    n.inputs.set("a", Wire::Const(Lit::BVec(vec![true, false])));
    g.nodes = vec![
        n,
        Node::new("c", Op::Cast(Ty::F32)).with("v", Wire::port("x", "y")),
        Node::new("cmp", Op::Compare(prism_nodes::Cmp::Ge)),
        Node::new("k", Op::Const(Lit::Rgba([0.1, 0.2, 0.3, 1.0]))),
    ];
    g.groups = vec![Group {
        title: "G".into(),
        nodes: vec!["c".into(), "a".into()],
        color: Some("#00ff00".into()),
    }];
    g.comments = vec![Comment {
        text: "note".into(),
        at: (1.0, 2.5),
        size: (3.0, 4.0),
    }];
    let text = write(&g);
    let back = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    // The writer sorts what is a set (nodes by id, group members).
    let mut want = g.clone();
    want.nodes.sort_by(|a, b| a.id.cmp(&b.id));
    want.groups[0].nodes.sort();
    assert_eq!(back, want);
    assert_eq!(write(&back), text);

    let sub = Graph::new(
        "wet",
        Kind::Subgraph {
            inputs: vec![SubPort {
                name: "base".into(),
                ty: Ty::VEC3,
            }],
            outputs: vec![SubPort {
                name: "roughness".into(),
                ty: Ty::F32,
            }],
        },
    );
    assert_eq!(parse(&write(&sub)).unwrap(), sub);
}

#[test]
fn some_and_color_spaces_are_accepted() {
    let g = parse(
        r##"Graph(version: 1, kind: Surface, name: "x", host: Some("rock"), contract: Some("surface@1"),
            properties: [
                Param(name: "a", ty: Color, default: Hex("#ffffff")),
                Param(name: "b", ty: Color, default: Srgba(1.0, 1.0, 1.0, 0.5)),
                Param(name: "c", ty: Color, default: (0.1, 0.2, 0.3, 1.0)),
            ])"##,
    )
    .unwrap();
    assert_eq!(g.host.as_deref(), Some("rock"));
    let colors: Vec<_> = g
        .properties
        .iter()
        .map(|p| match p {
            Property::Param { default, .. } => default.clone(),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(colors[0], Lit::Rgba([1.0, 1.0, 1.0, 1.0]));
    assert_eq!(colors[1], Lit::Rgba([1.0, 1.0, 1.0, 0.5]));
    assert_eq!(colors[2], Lit::Rgba([0.1, 0.2, 0.3, 1.0]));
}

// ---------------------------------------------------------------------------
// Errors: a line, a column and a "did you mean"
// ---------------------------------------------------------------------------

/// `(text, line, message fragment, help fragment)`.
#[test]
fn errors_name_the_line_and_suggest() {
    let head = "Graph(\n    version: 1,\n    kind: Surface,\n    name: \"x\",\n";
    let cases: &[(&str, u32, &str, &str)] = &[
        // An unknown top-level field.
        (
            "    contarct: \"surface@1\",\n    nodes: [],\n)",
            5,
            "unknown field `contarct`",
            "did you mean `contract`",
        ),
        // An unknown field of a node.
        (
            "    nodes: [\n        (id: \"a\", opp: Add),\n    ],\n)",
            6,
            "unknown field `opp`",
            "did you mean `op`",
        ),
        // An unknown op.
        (
            "    nodes: [\n        (id: \"a\", op: Mull),\n    ],\n)",
            6,
            "unknown op `Mull`",
            "did you mean `Mul`",
        ),
        (
            "    nodes: [\n        (id: \"a\", op: Smothstep),\n    ],\n)",
            6,
            "unknown op `Smothstep`",
            "did you mean `Smoothstep`",
        ),
        // An op that needs an argument, an op that takes none.
        (
            "    nodes: [\n        (id: \"a\", op: Input),\n    ],\n)",
            6,
            "`Input` takes an argument",
            "",
        ),
        (
            "    nodes: [\n        (id: \"a\", op: Mul(1)),\n    ],\n)",
            6,
            "`Mul` takes no argument",
            "",
        ),
        // A bad wire.
        (
            "    nodes: [\n        (id: \"a\", op: Add, in: (a: Frm(\"b\"))),\n    ],\n)",
            6,
            "expected From(..) or Const(..)",
            "`From(\"node\")`",
        ),
        // A bare integer.
        (
            "    nodes: [\n        (id: \"a\", op: Add, in: (a: Const(4))),\n    ],\n)",
            6,
            "bare integer `4` is ambiguous",
            "I32(4)",
        ),
        // A bad literal and a bad type.
        (
            "    nodes: [\n        (id: \"a\", op: Const(Rgbaa(1.0, 1.0, 1.0, 1.0))),\n    ],\n)",
            6,
            "unknown literal `Rgbaa(..)`",
            "did you mean `Rgba`",
        ),
        (
            "    properties: [\n        Param(name: \"a\", ty: Vec5, default: 1.0),\n    ],\n)",
            6,
            "unknown type `Vec5`",
            "did you mean",
        ),
        (
            "    properties: [\n        Param(name: \"a\", ty: F32, default: (1.0, 2.0)),\n    ],\n)",
            6,
            "default: expected F32, got Vec2",
            "",
        ),
        (
            "    properties: [\n        Param(name: \"a\", ty: F32, default: 1.0, ui: Rnge(0.0, 1.0)),\n    ],\n)",
            6,
            "unknown `ui`",
            "Range(min, max)",
        ),
        // An unknown field of a property and of the settings.
        (
            "    properties: [\n        Param(name: \"a\", ty: F32, defualt: 1.0),\n    ],\n)",
            6,
            "unknown field `defualt`",
            "did you mean `default`",
        ),
        (
            "    settings: (modle: Lit),\n)",
            5,
            "unknown field `modle`",
            "did you mean `model`",
        ),
        (
            "    settings: (model: Litt),\n)",
            5,
            "unknown model `Litt`",
            "did you mean `Lit`",
        ),
        // A missing field.
        (
            "    nodes: [\n        (op: Add),\n    ],\n)",
            6,
            "a node: missing field `id`",
            "",
        ),
        // Syntax: a missing comma, an unclosed list, a duplicate key.
        (
            "    nodes: [\n        (id: \"a\" op: Add),\n    ],\n)",
            6,
            "expected `,` or `)`",
            "",
        ),
        (
            "    nodes: [\n        (id: \"a\", op: Add),\n)",
            5,
            "`[` is never closed",
            "",
        ),
        ("    name: \"y\",\n)", 5, "duplicate field `name`", ""),
    ];
    for (tail, line, msg, help) in cases {
        let text = format!("{head}{tail}");
        let e = parse(&text).expect_err(tail);
        assert_eq!(e.line, *line, "{tail}\n-> {e}");
        assert!(e.message.contains(msg), "{tail}\n-> {e}");
        if !help.is_empty() {
            assert!(
                e.help.as_deref().is_some_and(|h| h.contains(help)),
                "{tail}\n-> {e}"
            );
        }
        assert_eq!(e.code, code::SYNTAX);
        // As a diagnostic: the file, the snippet and the same help.
        let d = e.diagnostic("materials/x.pgraph", &text);
        assert!(d.to_string().contains("materials/x.pgraph:"), "{d}");
    }
}

#[test]
fn a_missing_version_or_kind_is_an_error() {
    let e = parse("Graph(kind: Surface, name: \"x\")").unwrap_err();
    assert!(e.message.contains("no `version`"), "{e}");
    let e = parse("Graph(version: 1, name: \"x\")").unwrap_err();
    assert!(e.message.contains("missing field `kind`"), "{e}");
    let e = parse("Material(version: 1)").unwrap_err();
    assert!(e.message.contains("expected `Graph(..)`"), "{e}");
}

// ---------------------------------------------------------------------------
// Versioning
// ---------------------------------------------------------------------------

#[test]
fn a_newer_version_says_to_update_prism() {
    let e = parse("Graph(version: 2, kind: Surface, name: \"x\")").unwrap_err();
    assert_eq!(e.code, code::VERSION);
    assert!(e.message.contains("version 2"), "{e}");
    assert!(e.help.as_deref().unwrap().contains("update Prism"), "{e}");
    let e = parse("Graph(version: 0, kind: Surface, name: \"x\")").unwrap_err();
    assert_eq!(e.code, code::VERSION);
}

/// The machinery of `prism_nodes::migrate`, with a synthetic step from a version 0 that renamed
/// `title` to `name`: the older file is read as the current one, in memory.
#[test]
fn an_older_version_is_migrated_in_memory() {
    fn rename(fields: &mut Vec<Field>) {
        for f in fields.iter_mut() {
            if f.key == "title" {
                f.key = "name".into();
            }
        }
        // A migration may also drop what the new format does not have.
        fields.retain(|f| f.key != "legacy");
        let _ = K::Bool(true);
    }
    let migrations = [Migration {
        from: 0,
        apply: rename,
    }];
    let old = "Graph(version: 0, kind: Surface, title: \"old\", legacy: 1)";
    let g = parse_with(old, &migrations).unwrap();
    assert_eq!(g.name, "old");
    assert_eq!(g.version, 1);
    // Without the step the older file is an error naming the gap.
    assert!(parse("Graph(version: 0, kind: Surface, title: \"old\")").is_err());
    // A canonical write always writes the current version.
    assert!(write(&g).contains("version: 1,"));
}

/// prism-c9z.68: the thumbnail choices (a node's eye, size and shape, the light and the default
/// size) are in the file, round-trip in canonical form, and never reach the compiler.
#[test]
fn thumbnail_choices_are_saved_in_the_file_and_never_reach_the_compiler() {
    let with = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "looks",
    host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [],
    nodes: [
        (id: "a", op: Const(0.5), look: (eye: false), at: (0, 0)),
        (id: "b", op: Mul, in: (a: From("a"), b: Const(2.0)), look: (eye: true, size: Large, shape: Sphere), at: (200, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("b")), at: (400, 0)),
    ],
    preview: (light: (30.0, 45.0), size: Large),
)
"#;
    let g = prism_nodes::parse(with).expect("reads");
    assert_eq!(prism_nodes::write(&g), with, "canonical form round-trips");
    let b = g.node("b").unwrap().look.clone().unwrap();
    assert_eq!(
        (b.eye, b.size.as_deref(), b.shape.as_deref()),
        (Some(true), Some("Large"), Some("Sphere"))
    );
    assert_eq!(g.preview.as_ref().unwrap().light, Some((30.0, 45.0)));
    // The compiled text is the one of the graph without them.
    let without = with
        .replace(", look: (eye: false)", "")
        .replace(", look: (eye: true, size: Large, shape: Sphere)", "")
        .replace("    preview: (light: (30.0, 45.0), size: Large),\n", "");
    let g2 = prism_nodes::parse(&without).unwrap();
    let c = |g: &prism_nodes::Graph| {
        prism_nodes::compile(g, &prism_nodes::NodeLibrary::empty(), &Default::default())
    };
    let (c1, c2) = (c(&g), c(&g2));
    assert!(c1.ok() && c2.ok());
    assert_eq!((c1.key, &c1.wesl), (c2.key, &c2.wesl));
    // A typo is an error with the line and a suggestion.
    let bad = with.replace("size: Large, shape", "size: Larg, shape");
    let e = prism_nodes::parse(&bad).unwrap_err().to_string();
    assert!(
        e.contains("Larg") && e.contains("did you mean `Large`"),
        "{e}"
    );
}

/// U7 (M5 of the proposal): the main preview's state is in the file: the mesh, the light preset,
/// the background and the pinned node round-trip in canonical form next to the thumbnail choices
/// (the golden holds all of `look` and `preview`), never reach the compiler, a file without them
/// loads as before and a typo says what the choices are.
#[test]
fn the_main_previews_state_round_trips_in_the_golden_and_old_files_still_load() {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden/u7/preview_state.pgraph"),
    )
    .unwrap();
    let g = prism_nodes::parse(&golden).expect("reads");
    assert_eq!(prism_nodes::write(&g), golden, "canonical form round-trips");
    let p = g.preview.clone().unwrap();
    assert_eq!(p.light, Some((30.0, 45.0)));
    assert_eq!(p.size.as_deref(), Some("Large"));
    assert_eq!(
        (
            p.mesh.as_deref(),
            p.lighting.as_deref(),
            p.background.as_deref(),
            p.pin.as_deref()
        ),
        (Some("Torus"), Some("Rim"), Some("Checker"), Some("b"))
    );
    let b = g.node("b").unwrap().look.clone().unwrap();
    assert_eq!(
        (b.eye, b.size.as_deref(), b.shape.as_deref()),
        (Some(true), Some("Large"), Some("Sphere"))
    );
    // Not one byte of it reaches the compiler.
    let stripped = golden
        .replace(", look: (eye: false)", "")
        .replace(", look: (eye: true, size: Large, shape: Sphere)", "")
        .replace(
            "    preview: (light: (30.0, 45.0), size: Large, mesh: Torus, lighting: Rim, background: Checker, pin: \"b\"),\n",
            "",
        );
    let g2 = prism_nodes::parse(&stripped).unwrap();
    assert!(g2.preview.is_none() && g2.nodes.iter().all(|n| n.look.is_none()));
    let c = |g: &prism_nodes::Graph| {
        prism_nodes::compile(g, &prism_nodes::NodeLibrary::empty(), &Default::default())
    };
    let (c1, c2) = (c(&g), c(&g2));
    assert!(c1.ok() && c2.ok());
    assert_eq!((c1.key, &c1.wesl), (c2.key, &c2.wesl));
    // An old file (only the light and the size, as the first version of `preview` had) loads, and
    // writes back as it was.
    let old = golden.replace(
        ", mesh: Torus, lighting: Rim, background: Checker, pin: \"b\"",
        "",
    );
    let g3 = prism_nodes::parse(&old).unwrap();
    let p3 = g3.preview.clone().unwrap();
    assert!(
        p3.mesh.is_none() && p3.lighting.is_none() && p3.background.is_none() && p3.pin.is_none()
    );
    assert_eq!(prism_nodes::write(&g3), old);
    // A typo is an error with the line and a suggestion, for each of the new fields.
    for (bad, hint) in [
        ("mesh: Torus", "mesh: Tours"),
        ("lighting: Rim", "lighting: Rimm"),
        ("background: Checker", "background: Checkr"),
    ] {
        let text = golden.replace(bad, hint);
        let e = prism_nodes::parse(&text).unwrap_err().to_string();
        assert!(e.contains("did you mean"), "{hint}: {e}");
    }
}
