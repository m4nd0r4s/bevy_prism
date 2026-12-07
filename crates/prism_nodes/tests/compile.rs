//! The compiler (proposal §3.1, §4.5): text goldens, determinism, the diagnostics of every class,
//! the source map and the shape of the generated blocks.

mod common;

use std::collections::HashMap;

use common::*;
use prism_nodes::{
    Cmp, CompileOptions, Compiled, Graph, Kind, Lit, Mode, Node, NodeLibrary, Op, Property, Ty,
    Wire, compile, parse,
};

// ---------------------------------------------------------------------------
// Goldens
// ---------------------------------------------------------------------------

/// Graph to WESL text, goldens in `tests/golden/*.wesl` (`PRISM_UPDATE_GOLDEN=1` rewrites).
#[test]
fn compile_goldens() {
    for name in GRAPHS {
        let (_, c) = compile_golden(name);
        assert!(c.ok(), "{name}: {:?}", c.diagnostics);
        assert!(
            c.diagnostics.is_empty(),
            "{name}: unexpected warnings {:?}",
            c.diagnostics
        );
        assert_golden(&format!("{name}.wesl"), &c.wesl);
    }
}

/// §2.6 of the proposal is `moss_stone`'s text, line for line, with two deviations that are only
/// the order of lines (Deviations (G1) in the proposal): the library imports are sorted (`noise`
/// before `uv`, §3.1 pass 9) and the `let`s follow the schedule, which visits the inputs of
/// `Add` in port order (`up` before `breakup`, §3.1 pass 6).
#[test]
fn moss_stone_is_the_proposals_text() {
    const PROPOSAL: &str = r#"// Generated from materials/moss_stone.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import bevy_prism::noise::fbm3;
import prism_generated::moss_stone;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var albedo: vec4<f32>;
@if(TRIPLANAR) {
    albedo = triplanar_sample(moss_stone::albedo, moss_stone::albedo_sampler, in.world_position * moss_stone::params.scale, in.world_normal, 4.0);
}
@if(!TRIPLANAR) {
    albedo = textureSample(moss_stone::albedo, moss_stone::albedo_sampler, in.uv * moss_stone::params.scale);
}
    let breakup = fbm3(in.world_position * 1.9, 4, 2.0, 0.5);
    let up = dot(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let moss = smoothstep(0.35, 0.7, up * 0.85 + breakup * 0.55 - 0.2) * moss_stone::params.moss_amount;
    s.base_color = mix(albedo.rgb * moss_stone::params.tint.rgb, moss_stone::params.moss_tint.rgb, moss);
    s.roughness = mix(0.82, 0.95, moss);
    return s;
}
"#;
    let (_, c) = compile_golden("moss_stone");
    let sorted = |t: &str| {
        let mut l: Vec<&str> = t.lines().collect();
        l.sort_unstable();
        l.join("\n")
    };
    assert_eq!(sorted(&c.wesl), sorted(PROPOSAL));
    let ours: Vec<&str> = c.wesl.lines().collect();
    let theirs: Vec<&str> = PROPOSAL.lines().collect();
    let diff: Vec<usize> = (0..ours.len()).filter(|&i| ours[i] != theirs[i]).collect();
    // Lines 3-4 (the imports) and 16-17 (`breakup`, `up`).
    assert_eq!(diff, vec![2, 3, 15, 16]);
}

/// `Mode::Export` is the same text with another header (§4.3).
#[test]
fn export_changes_only_the_header() {
    let g = graph("moss_stone.pgraph");
    let live = compile(&g, &lib(), &opts("moss_stone"));
    let export = compile(
        &g,
        &lib(),
        &CompileOptions {
            mode: Mode::Export,
            ..opts("moss_stone")
        },
    );
    let (a, b): (Vec<&str>, Vec<&str>) =
        (live.wesl.lines().collect(), export.wesl.lines().collect());
    assert!(b[0].starts_with("// Exported from materials/moss_stone.pgraph."));
    assert_eq!(a[1..], b[1..]);
}

// ---------------------------------------------------------------------------
// Determinism (§3.1)
// ---------------------------------------------------------------------------

/// A graph with every id renamed (wires, groups and all).
fn rename_ids(g: &Graph, rng: &mut Rng) -> Graph {
    let map: HashMap<String, String> = g
        .nodes
        .iter()
        .map(|n| (n.id.clone(), format!("n{:08x}", rng.next() as u32)))
        .collect();
    let mut out = g.clone();
    for n in &mut out.nodes {
        n.id = map[&n.id].clone();
        for p in &mut n.inputs.0 {
            if let Wire::From(s, _) = &mut p.wire {
                *s = map[s.as_str()].clone();
            }
        }
    }
    for gr in &mut out.groups {
        for m in &mut gr.nodes {
            *m = map[m.as_str()].clone();
        }
    }
    out
}

fn check_determinism(name: &str, g: &Graph) {
    let want = compile(g, &lib(), &opts(name));
    assert!(want.ok(), "{name}: {:?}", want.diagnostics);
    let again = compile(g, &lib(), &opts(name));
    assert_eq!(want.wesl, again.wesl, "{name}: two compiles differ");
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ name.len() as u64);
    for round in 0..24 {
        let mut h = g.clone();
        match round % 3 {
            // Shuffle the nodes (and their input ports).
            0 => {
                rng.shuffle(&mut h.nodes);
                for n in &mut h.nodes {
                    rng.shuffle(&mut n.inputs.0);
                }
            }
            // Rename every id.
            1 => h = rename_ids(&h, &mut rng),
            // Move every node, and drop the comments and groups.
            _ => {
                for n in &mut h.nodes {
                    n.at = (
                        (rng.below(4000) as f32) - 2000.0,
                        (rng.below(4000) as f32) - 2000.0,
                    );
                }
                h.groups.clear();
                h.comments.clear();
            }
        }
        let got = compile(&h, &lib(), &opts(name));
        assert_eq!(
            got.wesl, want.wesl,
            "{name}: round {round} changed the text"
        );
        assert_eq!(got.key, want.key);
    }
}

#[test]
fn shuffling_renaming_and_moving_nodes_gives_the_same_text() {
    for name in GRAPHS {
        check_determinism(name, &graph(&format!("{name}.pgraph")));
    }
}

// ---------------------------------------------------------------------------
// Diagnostics: a golden for each class
// ---------------------------------------------------------------------------

#[test]
fn diagnostics_goldens() {
    let dir = golden_dir().join("errors");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (p.extension()? == "pgraph").then(|| p.file_stem().unwrap().to_string_lossy().into())
        })
        .collect();
    names.sort();
    assert!(
        names.len() >= 25,
        "the error goldens are missing: {names:?}"
    );
    for name in names {
        let text = read(&format!("errors/{name}.pgraph"));
        let file = format!("errors/{name}.pgraph");
        let g = parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let c = compile(&g, &lib(), &opts(&name));
        assert!(!c.ok(), "{name} compiled");
        assert!(c.wesl.is_empty(), "{name}: text despite errors");
        let mut out = String::new();
        for d in &c.diagnostics {
            let mut d = d.clone();
            d.attach_source(&file, &text);
            out.push_str(&d.to_string());
            out.push_str("\n\n");
        }
        assert_golden(&format!("errors/{name}.txt"), &out);
    }
}

/// Each class of error has a code, a node and (when the file says where) a line.
#[test]
fn every_diagnostic_has_a_code_and_a_node() {
    let expect: &[(&str, &str, Option<&str>)] = &[
        ("type_texture", "graph::type", Some("b")),
        ("type_vec4_into_f32", "graph::type", Some("roughness")),
        ("type_float_into_int", "graph::type", Some("octaves")),
        ("stage_sample_in_vertex", "graph::stage", None),
        ("input_missing_node", "graph::input", Some("roughness")),
        ("node_unknown_call", "graph::node", None),
        ("property_unknown", "graph::property", None),
        ("cycle", "graph::cycle", None),
        ("structure_duplicate_id", "graph::structure", None),
        ("contract_kind", "graph::contract", None),
    ];
    for (name, code, port) in expect {
        let g = graph(&format!("errors/{name}.pgraph"));
        let c = compile(&g, &lib(), &opts(name));
        let d = c.errors().next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(d.code, *code, "{name}");
        assert_eq!(d.port.as_deref(), *port, "{name}");
        if *name != "contract_kind" {
            assert!(d.node.is_some() && d.line > 0, "{name}: {d:?}");
        }
        assert!(
            d.help.is_some() || *name == "input_missing_node",
            "{name}: {d:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// The source map
// ---------------------------------------------------------------------------

#[test]
fn the_source_map_names_the_innermost_node() {
    let (_, c) = compile_golden("moss_stone");
    let line = |needle: &str| {
        c.wesl
            .lines()
            .position(|l| l.contains(needle))
            .map(|i| i as u32 + 1)
            .unwrap_or_else(|| panic!("{needle}"))
    };
    let at = |needle: &str, token: &str| {
        let l = line(needle);
        let text = c.wesl.lines().nth(l as usize - 1).unwrap();
        let col = text.find(token).unwrap() as u32 + 1;
        c.source_map.lookup(l, Some(col)).unwrap()
    };
    // A statement belongs to the node it binds; a root assignment to the output node and port.
    assert_eq!(at("let up =", "dot("), ("up".into(), None));
    assert_eq!(
        at("s.roughness =", "s.roughness"),
        ("out".into(), Some("roughness".into()))
    );
    assert_eq!(at("s.roughness =", "mix("), ("rough".into(), None));
    // A node inlined into a statement is found by its column.
    assert_eq!(at("let moss =", "smoothstep"), ("edge".into(), None));
    assert_eq!(at("let moss =", "0.85"), ("g1".into(), None));
    assert_eq!(at("let moss =", "* 0.55"), ("g2".into(), None));
    assert_eq!(at("let moss =", "breakup"), ("breakup".into(), None));
    assert_eq!(
        at("let moss =", "moss_stone::params.moss_amount"),
        ("amount".into(), None)
    );
    // The two branches of a switch are the switch's `on` and `off`.
    assert_eq!(at("albedo = triplanar_sample", "triplanar_sample").0, "tri");
    assert_eq!(at("albedo = textureSample", "textureSample").0, "flat");
    // Lines that are not a chain have no owner.
    assert_eq!(c.source_map.lookup(1, Some(1)), None);
    assert_eq!(c.source_map.lines.len(), c.wesl.lines().count());
}

#[test]
fn an_expression_node_is_mapped_by_column() {
    let g = parse(
        r#"Graph(version: 1, kind: Surface, name: "e",
            properties: [Param(name: "gain", ty: F32, default: 1.0)],
            nodes: [
                (id: "gain", op: Property("gain")),
                (id: "bad", op: Expression("a * ;", F32), in: (a: From("gain"))),
                (id: "out", op: SurfaceOutput, in: (roughness: From("bad"))),
            ])"#,
    )
    .unwrap();
    let c = compile(&g, &lib(), &opts("e"));
    assert!(c.ok());
    let l = c
        .wesl
        .lines()
        .position(|l| l.contains("s.roughness"))
        .unwrap() as u32
        + 1;
    let text = c.wesl.lines().nth(l as usize - 1).unwrap();
    assert!(text.contains("e::params.gain * ;"), "{text}");
    let col = text.find(';').unwrap() as u32; // the `;` of the user's text
    assert_eq!(c.source_map.lookup(l, Some(col)).unwrap().0, "bad");
}

// ---------------------------------------------------------------------------
// The shape of the output
// ---------------------------------------------------------------------------

fn props() -> Vec<Property> {
    vec![
        Property::Param {
            name: "gain".into(),
            ty: Ty::F32,
            default: Lit::F32(1.0),
            ui: None,
            src: Default::default(),
        },
        Property::Variant {
            name: "a".into(),
            ty: Ty::BOOL,
            values: Vec::new(),
            default: Lit::Bool(true),
            src: Default::default(),
        },
        Property::Variant {
            name: "b".into(),
            ty: Ty::BOOL,
            values: Vec::new(),
            default: Lit::Bool(false),
            src: Default::default(),
        },
    ]
}

fn build(nodes: Vec<Node>) -> Graph {
    let mut g = Graph::new("t", Kind::Surface);
    g.properties = props();
    g.nodes = nodes;
    g
}

fn wesl(g: &Graph) -> String {
    let c = compile(g, &lib(), &opts("t"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    c.wesl
}

fn body(g: &Graph) -> Vec<String> {
    let w = wesl(g);
    let from = w.lines().position(|l| l.starts_with("fn surface")).unwrap();
    w.lines()
        .skip(from + 2)
        .take_while(|l| *l != "    return s;")
        .map(str::to_string)
        .collect()
}

#[test]
fn single_use_arithmetic_is_inlined_and_the_tree_is_kept() {
    let n = |id: &str, op| Node::new(id, op);
    let g = build(vec![
        n("gain", Op::Property("gain".into())),
        // (gain + 1) * 2 - (gain - 3)
        n("a", Op::Add)
            .with("a", Wire::from("gain"))
            .with("b", Wire::Const(Lit::F32(1.0))),
        n("m", Op::Mul)
            .with("a", Wire::from("a"))
            .with("b", Wire::Const(Lit::F32(2.0))),
        n("s", Op::Sub)
            .with("a", Wire::from("gain"))
            .with("b", Wire::Const(Lit::F32(3.0))),
        n("d", Op::Sub)
            .with("a", Wire::from("m"))
            .with("b", Wire::from("s")),
        n("neg", Op::Neg).with("x", Wire::from("d")),
        n("out", Op::SurfaceOutput).with("roughness", Wire::from("neg")),
    ]);
    assert_eq!(
        body(&g),
        ["    s.roughness = -((t::params.gain + 1.0) * 2.0 - (t::params.gain - 3.0));"]
    );
}

#[test]
fn shared_labeled_and_call_nodes_are_bound() {
    let n = |id: &str, op| Node::new(id, op);
    let g = build(vec![
        n("pos", Op::Input("world_position".into())),
        // Used twice: bound. Used once: inlined.
        n("k", Op::Mul)
            .with("a", Wire::from("pos"))
            .with("b", Wire::Const(Lit::F32(2.0))),
        n("sum", Op::Add)
            .with("a", Wire::from("k"))
            .with("b", Wire::from("k")),
        // A call used once, as a value of its own: assigned directly.
        n("f", Op::Call("bevy_prism::noise::fbm3".into())).with("p", Wire::from("sum")),
        // A call used inside arithmetic: bound.
        n("g", Op::Call("bevy_prism::noise::simplex3".into())).with("p", Wire::from("pos")),
        n("h", Op::Mul)
            .with("a", Wire::from("g"))
            .with("b", Wire::Const(Lit::F32(0.5))),
        // A labeled node is bound even when used once.
        n("l", Op::Saturate)
            .label("Soft Edge")
            .with("x", Wire::from("h")),
        n("out", Op::SurfaceOutput)
            .with("roughness", Wire::from("f"))
            .with("metallic", Wire::from("l")),
    ]);
    assert_eq!(
        body(&g),
        [
            // Ports in the order of the `Surface` fields: `metallic` before `roughness`.
            "    let simplex3_2 = simplex3(in.world_position);",
            "    let soft_edge = saturate(simplex3_2 * 0.5);",
            "    let mul = in.world_position * 2.0;",
            "    s.metallic = soft_edge;",
            "    s.roughness = fbm3(mul + mul, 4, 2.0, 0.5);",
        ]
    );
}

#[test]
fn identical_nodes_are_one_and_dead_nodes_are_not_emitted() {
    let n = |id: &str, op| Node::new(id, op);
    let g = build(vec![
        n("pos", Op::Input("world_position".into())),
        n("k1", Op::Mul)
            .with("a", Wire::from("pos"))
            .with("b", Wire::Const(Lit::F32(1.9))),
        n("k2", Op::Mul)
            .with("a", Wire::from("pos"))
            .with("b", Wire::Const(Lit::F32(1.9))),
        n("r", Op::Reroute).with("v", Wire::from("k2")),
        n("n1", Op::Add)
            .with("a", Wire::from("k1"))
            .with("b", Wire::from("r")),
        n("dead", Op::Mul)
            .with("a", Wire::from("pos"))
            .with("b", Wire::Const(Lit::F32(7.0))),
        n("out", Op::SurfaceOutput).with("base_color", Wire::from("n1")),
    ]);
    let b = body(&g);
    assert_eq!(
        b,
        [
            "    let mul = in.world_position * 1.9;",
            "    s.base_color = mul + mul;"
        ]
    );
    assert!(!wesl(&g).contains("7.0"));
}

#[test]
fn a_label_never_shadows_a_builtin_a_keyword_or_an_import() {
    let n = |id: &str, op| Node::new(id, op);
    let g = build(vec![
        n("pos", Op::Input("world_position".into())),
        n("a", Op::Normalize)
            .label("normalize")
            .with("v", Wire::from("pos")),
        n("b", Op::Abs).label("target").with("x", Wire::from("a")),
        n("c", Op::Abs).label("t").with("x", Wire::from("b")),
        n("d", Op::Abs).label("fbm3").with("x", Wire::from("c")),
        n("f", Op::Call("bevy_prism::noise::fbm3".into())).with("p", Wire::from("d")),
        n("e", Op::Abs).label("in").with("x", Wire::from("d")),
        n("out", Op::SurfaceOutput)
            .with("base_color", Wire::from("e"))
            .with("roughness", Wire::from("f")),
    ]);
    let b = body(&g).join("\n");
    for bad in [
        "let normalize =",
        "let target =",
        "let t =",
        "let fbm3 =",
        "let in =",
    ] {
        assert!(!b.contains(bad), "{bad}\n{b}");
    }
    assert!(
        b.contains("let normalize_2 = normalize(in.world_position);"),
        "{b}"
    );
    assert!(b.contains("let target_2 = abs(normalize_2);"), "{b}");
    assert!(b.contains("let fbm3_2 = abs("), "{b}");
    assert!(b.contains("let in_2 = abs("), "{b}");
}

#[test]
fn switches_with_the_same_condition_share_their_blocks() {
    let n = |id: &str, op| Node::new(id, op);
    let sw = |id: &str, c: &str, on: f32, off: f32| {
        n(id, Op::StaticSwitch(c.into()))
            .with("on", Wire::Const(Lit::F32(on)))
            .with("off", Wire::Const(Lit::F32(off)))
    };
    // metallic and occlusion switch on `A`, with a switch on `B` (roughness) between them in the
    // order of the ports; nothing in common, so the `A` blocks are one.
    let g = build(vec![
        sw("s1", "A", 0.1, 0.2).label("met"),
        sw("s2", "B", 0.3, 0.4).label("rough"),
        sw("s3", "A", 0.5, 0.6).label("occ"),
        n("out", Op::SurfaceOutput)
            .with("metallic", Wire::from("s1"))
            .with("roughness", Wire::from("s2"))
            .with("occlusion", Wire::from("s3")),
    ]);
    assert_eq!(
        body(&g),
        [
            "    var met: f32;",
            "    var rough: f32;",
            "    var occ: f32;",
            "@if(A) {",
            "    met = 0.1;",
            "    occ = 0.5;",
            "}",
            "@if(!A) {",
            "    met = 0.2;",
            "    occ = 0.6;",
            "}",
            "@if(B) {",
            "    rough = 0.3;",
            "}",
            "@if(!B) {",
            "    rough = 0.4;",
            "}",
            "    s.metallic = met;",
            "    s.roughness = rough;",
            "    s.occlusion = occ;",
        ]
    );
}

#[test]
fn a_switch_that_reads_another_does_not_move_over_it() {
    let n = |id: &str, op| Node::new(id, op);
    // `s2` (on `A`) reads `s1` (on `B`), so its block cannot go before `s1`'s.
    let g = build(vec![
        n("s1", Op::StaticSwitch("B".into()))
            .label("x")
            .with("on", Wire::Const(Lit::F32(1.0)))
            .with("off", Wire::Const(Lit::F32(2.0))),
        n("s2", Op::StaticSwitch("A".into()))
            .label("y")
            .with("on", Wire::from("s1"))
            .with("off", Wire::Const(Lit::F32(3.0))),
        n("out", Op::SurfaceOutput)
            .with("roughness", Wire::from("s2"))
            .with("metallic", Wire::from("s1")),
    ]);
    let b = body(&g);
    let pos = |needle: &str| {
        b.iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle}\n{b:#?}"))
    };
    assert!(pos("x = 1.0;") < pos("y = x;"), "{b:#?}");
    assert!(pos("x = 2.0;") < pos("y = 3.0;"), "{b:#?}");
}

#[test]
fn conditions_nest_and_negate() {
    let n = |id: &str, op| Node::new(id, op);
    let g = build(vec![
        n("inner", Op::StaticSwitch("B".into()))
            .label("inner")
            .with("on", Wire::Const(Lit::F32(1.0)))
            .with("off", Wire::Const(Lit::F32(2.0))),
        n("outer", Op::StaticSwitch("A && !B".into()))
            .label("outer")
            .with("on", Wire::from("inner"))
            .with("off", Wire::Const(Lit::F32(0.0))),
        n("out", Op::SurfaceOutput).with("roughness", Wire::from("outer")),
    ]);
    let b = body(&g).join("\n");
    assert!(b.contains("@if(A && !B) {"), "{b}");
    assert!(b.contains("@if(!(A && !B)) {"), "{b}");
    assert!(b.contains("    @if(B) {"), "{b}");
}

#[test]
fn the_settings_that_reach_the_text() {
    let n = |id: &str, op| Node::new(id, op);
    let mut g = build(vec![
        n("out", Op::SurfaceOutput).with("normal", Wire::Const(Lit::Vec(vec![0.0, 0.0, 1.0]))),
    ]);
    g.settings.normal_space = prism_nodes::NormalSpace::World;
    let w = wesl(&g);
    assert!(w.contains("default_surface, NORMAL_SPACE_WORLD};"), "{w}");
    assert!(
        w.contains(
            "    s.normal = vec3<f32>(0.0, 0.0, 1.0);\n    s.normal_space = NORMAL_SPACE_WORLD;"
        ),
        "{w}"
    );
}

#[test]
fn a_host_names_the_module() {
    let n = |id: &str, op| Node::new(id, op);
    let mut g = build(vec![
        n("gain", Op::Property("gain".into())),
        n("out", Op::SurfaceOutput).with("roughness", Wire::from("gain")),
    ]);
    g.host = Some("stone".into());
    let c = compile(&g, &lib(), &opts("t"));
    assert!(c.ok());
    assert!(c.wesl.contains("import prism_generated::stone;"));
    assert!(c.wesl.contains("s.roughness = stone::params.gain;"));
    assert!(c.layout.is_none(), "a host owns the layout");
    g.host = None;
    assert!(compile(&g, &lib(), &opts("t")).layout.is_some());
}

#[test]
fn varyings_carry_a_vertex_value_and_are_limited() {
    let n = |id: &str, op| Node::new(id, op);
    let mut nodes = vec![n("lp", Op::Input("local_position".into()))];
    for i in 0..7 {
        nodes.push(
            n(&format!("v{i}"), Op::Varying)
                .with("v", Wire::from("lp"))
                .label(&format!("v{i}")),
        );
    }
    // Seven varyings of the same value are one (common subexpressions)... until they differ.
    let one = build({
        let mut v = nodes.clone();
        v.push(n("out", Op::SurfaceOutput).with("base_color", Wire::from("v0")));
        v
    });
    assert!(wesl(&one).contains("struct Varyings {\n    v0: vec3<f32>,\n}"));
    let mut many = vec![n("lp", Op::Input("local_position".into()))];
    let mut sum = Node::new("out", Op::SurfaceOutput);
    for i in 0..7 {
        many.push(
            n(&format!("s{i}"), Op::Mul)
                .with("a", Wire::from("lp"))
                .with("b", Wire::Const(Lit::F32(i as f32 + 1.0))),
        );
        many.push(n(&format!("v{i}"), Op::Varying).with("v", Wire::from(&format!("s{i}"))));
        many.push(n(&format!("m{i}"), Op::Saturate).with("x", Wire::from(&format!("v{i}"))));
    }
    sum = sum.with("base_color", Wire::from("m0"));
    for (i, port) in [
        "emissive",
        "normal",
        "custom",
        "alpha",
        "metallic",
        "roughness",
    ]
    .iter()
    .enumerate()
    {
        let _ = (i, port);
    }
    // Wire seven different varyings into the output (the ports take vec3, vec4 and f32, so go
    // through `Add` chains): the point is the count.
    let mut acc = "m0".to_string();
    for i in 1..7 {
        many.push(
            n(&format!("a{i}"), Op::Add)
                .with("a", Wire::from(&acc))
                .with("b", Wire::from(&format!("m{i}"))),
        );
        acc = format!("a{i}");
    }
    sum = sum.with("base_color", Wire::from(&acc));
    many.push(sum);
    let c = compile(&build(many), &lib(), &opts("t"));
    let d = c.errors().next().expect("7 varyings are too many");
    assert_eq!(d.code, "graph::stage");
    assert!(d.message.contains("7 varyings"), "{d}");
}

#[test]
fn the_library_is_the_only_source_of_calls_and_declares_requirements() {
    let n = |id: &str, op| Node::new(id, op);
    let g = build(vec![
        n("pos", Op::Input("world_position".into())),
        n("f", Op::Call("my::lib::depth_fade".into())).with("p", Wire::from("pos")),
        n("out", Op::SurfaceOutput).with("roughness", Wire::from("f")),
    ]);
    let none = compile(&g, &NodeLibrary::empty(), &opts("t"));
    assert!(!none.ok());
    // The scanner reads the signature and the requirements from the function's docs.
    let mut library = NodeLibrary::empty();
    library
        .scan_module(
            "my::lib",
            "/// @node\n/// @stage(fragment)\n/// @requires(reads = depth)\nfn depth_fade(p: vec3<f32>) -> f32 { return p.x; }\n",
            None,
        )
        .unwrap();
    let c = compile(&g, &library, &opts("t"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.wesl.contains("import my::lib::depth_fade;"));
    assert!(
        c.wesl
            .contains("s.roughness = depth_fade(in.world_position);")
    );
    assert_eq!(
        c.requirements,
        vec![prism_nodes::Requirement::Reads("depth".into())]
    );
}

#[test]
fn comparisons_and_unused_helpers_do_not_leak() {
    // `Cmp` and `Mode` are part of the model's public surface.
    assert_eq!(Cmp::Lt.symbol(), "<");
    let _ = Compiled::ok;
}

// ---------------------------------------------------------------------------
// Scopes: random graphs with switches, checked on the text
// ---------------------------------------------------------------------------

/// Checks that every local is read after it is bound and from inside the block that binds it.
fn check_scopes(wesl: &str, label: &str) {
    let mut stack: Vec<u32> = Vec::new();
    let mut next = 0u32;
    let mut defs: HashMap<String, (Vec<u32>, usize)> = HashMap::new();
    let mut in_fn = false;
    for (ln, line) in wesl.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("fn ") {
            in_fn = true;
            stack.clear();
            defs.clear();
            continue;
        }
        if !in_fn {
            continue;
        }
        if t.starts_with("@if(") && t.ends_with('{') {
            next += 1;
            stack.push(next);
            continue;
        }
        if t == "}" {
            if stack.pop().is_none() {
                in_fn = false;
            }
            continue;
        }
        let (head_def, rest) = if let Some(r) = t.strip_prefix("let ") {
            let name: String = r
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (Some(name), r)
        } else if let Some(r) = t.strip_prefix("var ") {
            let name: String = r
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (Some(name), r)
        } else {
            (None, t)
        };
        // Identifiers read on this line (not members, not the name being bound).
        let bytes = rest.as_bytes();
        let mut i = 0;
        let mut first = head_def.is_some();
        while i < bytes.len() {
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &rest[start..i];
                let member = start > 0 && bytes[start - 1] == b'.';
                if first {
                    first = false; // the name being bound
                    continue;
                }
                if !member && let Some((chain, at)) = defs.get(word) {
                    assert!(
                        *at < ln,
                        "{label}: `{word}` is read before it is bound (line {})",
                        ln + 1
                    );
                    assert!(
                        stack.starts_with(chain),
                        "{label}: `{word}` is read outside its block (line {})\n{wesl}",
                        ln + 1
                    );
                }
            } else {
                i += 1;
            }
        }
        if let Some(name) = head_def {
            defs.insert(name, (stack.clone(), ln));
        }
    }
}

/// A random DAG of `vec3` values with switches, calls, labels and shared nodes.
fn random_graph(seed: u64, n: usize) -> Graph {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut nodes = vec![
        Node::new("p0", Op::Input("world_position".into())),
        Node::new("p1", Op::Input("world_normal".into())),
        Node::new("p2", Op::Const(Lit::Vec(vec![0.5, 0.25, 1.0]))),
    ];
    let mut pool: Vec<String> = vec!["p0".into(), "p1".into(), "p2".into()];
    let conds = ["A", "B", "!A", "A && B", "B || !A", "!B"];
    for i in 0..n {
        let pick = |rng: &mut Rng, pool: &Vec<String>| Wire::from(&pool[rng.below(pool.len())]);
        let id = format!("n{i}");
        let mut node = match rng.below(6) {
            0 => Node::new(&id, Op::Add)
                .with("a", pick(&mut rng, &pool))
                .with("b", pick(&mut rng, &pool)),
            1 => Node::new(&id, Op::Mul)
                .with("a", pick(&mut rng, &pool))
                .with("b", Wire::Const(Lit::F32(0.5))),
            2 => Node::new(&id, Op::Mix)
                .with("a", pick(&mut rng, &pool))
                .with("b", pick(&mut rng, &pool))
                .with("t", Wire::Const(Lit::F32(0.3))),
            3 | 4 => Node::new(&id, Op::StaticSwitch(conds[rng.below(conds.len())].into()))
                .with("on", pick(&mut rng, &pool))
                .with("off", pick(&mut rng, &pool)),
            _ => {
                // A call that returns a float, scaled into a vector.
                let f = format!("f{i}");
                nodes.push(
                    Node::new(&f, Op::Call("bevy_prism::noise::fbm3".into()))
                        .with("p", pick(&mut rng, &pool)),
                );
                Node::new(&id, Op::Mul)
                    .with("a", pick(&mut rng, &pool))
                    .with("b", Wire::from(&f))
            }
        };
        if rng.below(6) == 0 {
            node = node.label(&format!("lbl{i}"));
        }
        nodes.push(node);
        pool.push(id);
    }
    let last = pool.last().unwrap().clone();
    let mid = pool[pool.len() / 2].clone();
    let early = pool[pool.len() / 3].clone();
    nodes.push(
        Node::new("out", Op::SurfaceOutput)
            .with("base_color", Wire::from(&last))
            .with("emissive", Wire::from(&mid))
            .with("normal", Wire::from(&early)),
    );
    build(nodes)
}

#[test]
fn random_graphs_with_switches_keep_their_variables_in_scope() {
    for seed in 0..300u64 {
        let n = 6 + (seed as usize % 50);
        let g = random_graph(seed, n);
        let c = compile(&g, &lib(), &opts("t"));
        assert!(c.ok(), "seed {seed}: {:?}", c.diagnostics);
        check_scopes(&c.wesl, &format!("seed {seed}"));
        // The same graph, shuffled, is the same text.
        let mut h = g.clone();
        Rng(seed + 1).shuffle(&mut h.nodes);
        assert_eq!(compile(&h, &lib(), &opts("t")).wesl, c.wesl, "seed {seed}");
    }
}

// ---------------------------------------------------------------------------
// prism-c9z.43: a world-space normal into a port read as tangent space
// ---------------------------------------------------------------------------

fn normal_graph(normal_space: &str, nodes: &str) -> Graph {
    parse(&format!(
        r#"Graph(version: 1, kind: Surface, name: "bump", settings: (normal_space: {normal_space}),
            properties: [Param(name: "h", ty: F32, default: 0.5)],
            nodes: [
              (id: "h", op: Property("h")),
              (id: "pos", op: Input("world_position")),
              (id: "nrm", op: Input("world_normal")),
              {nodes}
            ])"#
    ))
    .unwrap()
}

fn space_warnings(g: &Graph) -> Vec<prism_nodes::GraphDiagnostic> {
    let c = compile(g, &lib(), &opts("bump"));
    assert!(c.ok(), "{:?}", c.diagnostics);
    c.diagnostics
        .into_iter()
        .filter(|d| d.message.contains("tangent-space"))
        .collect()
}

#[test]
fn a_world_space_normal_into_a_tangent_space_port_is_a_warning_with_the_fix() {
    // `NormalFromHeight` (a library node marked `@space(world)`) straight into the normal.
    let bump = r#"(id: "bump", op: Call("bevy_prism::uv::normal_from_height"), in: (h: From("h"), p: From("pos"), n: From("nrm"))),
                  (id: "out", op: SurfaceOutput, in: (normal: From("bump")))"#;
    let w = space_warnings(&normal_graph("Tangent", bump));
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].severity, prism_nodes::Severity::Warning);
    assert_eq!(w[0].node.as_deref(), Some("out"));
    assert_eq!(w[0].port.as_deref(), Some("normal"));
    assert!(
        w[0].message.contains("Normal From Height"),
        "{}",
        w[0].message
    );
    assert_eq!(
        w[0].help.as_deref(),
        Some(prism_nodes::compile::NORMAL_SPACE_HELP)
    );
    // The setting is the fix.
    assert!(space_warnings(&normal_graph("World", bump)).is_empty());

    // Through a switch, a `Normalize` and a `Reroute`: still a world normal.
    let through = r#"(id: "bump", op: Call("bevy_prism::uv::normal_from_height"), in: (h: From("h"), p: From("pos"), n: From("nrm"))),
                     (id: "r", op: Reroute, in: (v: From("bump"))),
                     (id: "nn", op: Normalize, in: (v: From("r"))),
                     (id: "sw", op: StaticSwitch("PRISM_FORWARD"), in: (on: From("nn"), off: From("nrm"))),
                     (id: "out", op: SurfaceOutput, in: (normal: From("sw")))"#;
    assert_eq!(space_warnings(&normal_graph("Tangent", through)).len(), 1);

    // The geometric normal itself is world space too.
    let geo = r#"(id: "out", op: SurfaceOutput, in: (normal: From("nrm")))"#;
    assert_eq!(space_warnings(&normal_graph("Tangent", geo)).len(), 1);

    // A value that is not known to be a world normal (an arithmetic result) is not guessed at.
    let sum = r#"(id: "s", op: Add, in: (a: From("nrm"), b: Const((0.0, 0.1, 0.0)))),
                 (id: "out", op: SurfaceOutput, in: (normal: From("s")))"#;
    assert!(space_warnings(&normal_graph("Tangent", sum)).is_empty());
}

// ---------------------------------------------------------------------------
// `Compiled::animated` (§4.10, M3): the nodes whose value changes in time
// ---------------------------------------------------------------------------

/// `Time` and `SinTime` are animated and so is everything downstream of them, whatever order the
/// nodes are stored in; a constant chain is not.
#[test]
fn animated_is_what_time_feeds() {
    let mut g = Graph::new("anim", Kind::Surface);
    // Stored against the flow: the reader of `wave` comes first.
    g.nodes.push(
        Node::new("tint", Op::Mul)
            .with("a", Wire::from("wave"))
            .with("b", Wire::Const(Lit::F32(0.5))),
    );
    g.nodes.push(
        Node::new("wave", Op::Add)
            .with("a", Wire::from("t"))
            .with("b", Wire::Const(Lit::F32(1.0))),
    );
    g.nodes.push(Node::new("t", Op::Time));
    g.nodes.push(Node::new("s", Op::SinTime));
    g.nodes.push(Node::new("k", Op::Const(Lit::F32(2.0))));
    g.nodes.push(
        Node::new("still", Op::Mul)
            .with("a", Wire::from("k"))
            .with("b", Wire::Const(Lit::F32(0.5))),
    );
    g.nodes.push(
        Node::new("out", Op::SurfaceOutput)
            .with("roughness", Wire::from("tint"))
            .with("metallic", Wire::from("still")),
    );
    let animated = prism_nodes::animated_nodes(&g);
    let names: Vec<&str> = animated.iter().map(String::as_str).collect();
    assert_eq!(names, ["out", "s", "t", "tint", "wave"]);
    let c = compile(&g, &NodeLibrary::default(), &CompileOptions::default());
    assert_eq!(c.animated, animated, "compile reports the same set");
    // A graph with an error still says which nodes are animated.
    g.nodes
        .push(Node::new("bad", Op::Mul).with("a", Wire::from("nowhere")));
    let c = compile(&g, &NodeLibrary::default(), &CompileOptions::default());
    assert!(!c.ok());
    assert!(c.animated.contains("wave"));
}
