//! The thumbnails (proposal §4.2, session G7): the atlas module a preview compile writes, its
//! per-node reasons, and the single-node preview of "Preview this node". Text only, no GPU:
//! `prism_asset/tests/graph_compile.rs` composes and validates the atlas with naga, and
//! `prism_inspector_core/tests/graph_preview.rs` draws it.
//!
//!   cargo test -p prism_nodes --test preview

mod common;

use common::*;
use prism_nodes::{
    CompileOptions, Compiled, GraphStore, Mode, NodePreview, PreviewChain, PreviewKind,
    PreviewState, compile, parse, write,
};

/// A texture-effect chain, step by step: the tiling of the UV, the texture read at it, an overlay
/// blend, the luminance, a posterize and a normal made from the two. Written by hand; the golden
/// is the canonical text.
const CHAIN: &str = r#"Graph(
    version: 1, kind: Surface, name: "texture_chain",
    settings: (model: Lit),
    properties: [
        Texture(name: "albedo", dim: D2),
        Param(name: "steps", ty: F32, default: 4.0),
        Instance(name: "wetness", ty: F32, default: 0.25),
    ],
    nodes: [
        (id: "uv", op: Input("uv"), at: (0, 0)),
        (id: "tiling", op: Call("bevy_prism::uv::tiling_offset"), in: (uv: From("uv"), tiling: Const((0.8, 0.8)), offset: Const((0.1, 0.1))), at: (200, 0)),
        (id: "albedo", op: Property("albedo"), at: (200, 120)),
        (id: "sample", op: SampleTexture2d, in: (tex: From("albedo"), uv: From("tiling")), at: (400, 0)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("sample")), at: (600, 0)),
        (id: "blend", op: Call("bevy_prism::color::blend_overlay"), in: (base: From("rgb"), blend: Const((0.85, 0.5, 0.25))), at: (800, 0)),
        (id: "lum", op: Dot, in: (a: From("blend"), b: Const((0.299, 0.587, 0.114))), at: (1000, 0)),
        (id: "steps", op: Property("steps"), at: (1000, 120)),
        (id: "post", op: Call("bevy_prism::math::posterize"), in: (x: From("lum"), steps: From("steps")), at: (1200, 0)),
        (id: "ncomb", op: Combine, in: (x: From("lum"), y: From("post"), z: Const(1.0)), at: (1400, 0)),
        (id: "normal", op: Call("bevy_prism::uv::normal_strength"), in: (n: From("ncomb"), strength: Const(1.5)), at: (1600, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("blend"), roughness: From("post"), normal: From("normal")), at: (1800, 0)),
        (id: "pos", op: Input("world_position"), at: (0, 300)),
        (id: "bump", op: Call("bevy_prism::noise::fbm3"), in: (p: From("pos"), octaves: Const(I32(4)), lacunarity: Const(2.0), gain: Const(0.5)), at: (200, 300)),
        (id: "wet", op: Property("wetness"), at: (200, 400)),
        (id: "ddx", op: Ddx, in: (x: From("uv")), at: (0, 500)),
        (id: "tx", op: Swizzle("x"), in: (v: From("tiling")), at: (0, 600)),
        (id: "ty", op: Swizzle("y"), in: (v: From("tiling")), at: (0, 700)),
        (id: "ux", op: Swizzle("x"), in: (v: From("uv")), at: (0, 900)),
        (id: "uy", op: Swizzle("y"), in: (v: From("uv")), at: (0, 1000)),
        (id: "show_uv", op: Combine, in: (x: From("ux"), y: From("uy"), z: Const(0.0)), at: (200, 900)),
        (id: "show_tiling", op: Combine, in: (x: From("tx"), y: From("ty"), z: Const(0.0)), at: (200, 600)),
        (id: "show_lum", op: Combine, in: (x: From("lum"), y: From("lum"), z: From("lum")), at: (200, 700)),
        (id: "show_post", op: Combine, in: (x: From("post"), y: From("post"), z: From("post")), at: (200, 800)),
    ],
)"#;

fn chain() -> prism_nodes::Graph {
    parse(CHAIN).unwrap()
}

const STEPS: &[&str] = &[
    "tiling", "sample", "blend", "lum", "post", "ncomb", "normal",
];

fn atlas(ids: &[&str]) -> Compiled {
    atlas_of(&chain(), ids)
}

fn atlas_of(g: &prism_nodes::Graph, ids: &[&str]) -> Compiled {
    compile(
        g,
        &lib(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            mode: Mode::Preview(ids.iter().map(|s| s.to_string()).collect()),
            store: GraphStore::new(),
            ..Default::default()
        },
    )
}

fn state<'a>(c: &'a Compiled, node: &str) -> &'a PreviewState {
    &c.previews
        .iter()
        .find(|p| p.node == node)
        .unwrap_or_else(|| panic!("no preview of `{node}`: {:?}", c.previews))
        .state
}

fn unavailable(c: &Compiled, node: &str) -> String {
    match state(c, node) {
        PreviewState::Unavailable(why) => why.clone(),
        other => panic!("`{node}` should have no thumbnail, has {other:?}"),
    }
}

#[test]
fn the_chain_is_canonical() {
    assert_golden("g7/texture_chain.pgraph", &write(&chain()));
}

#[test]
fn the_atlas_is_one_switch_over_the_tag_with_a_case_for_each_node() {
    let mut ids: Vec<&str> = vec!["uv"];
    ids.extend(STEPS);
    let c = atlas(&ids);
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g7/atlas_texture_chain.wesl", &c.wesl);
    // Eight tiles, one pipeline: the whole graph is one module with one `switch`.
    assert_eq!(c.wesl.matches("switch in.tag").count(), 1);
    for k in 0..ids.len() {
        assert!(
            c.wesl.contains(&format!("case {k}u: {{")),
            "case {k}\n{}",
            c.wesl
        );
    }
    assert!(c.wesl.contains("default: {}"));
    // A switch on the tag is not uniform: a sample takes a level, never implicit derivatives.
    assert!(!c.wesl.contains("textureSample("), "{}", c.wesl);
    assert!(
        c.wesl.contains("textureSampleLevel(") && c.wesl.contains("pv_lod("),
        "{}",
        c.wesl
    );
    // Every tile is drawn through the display function.
    assert!(
        c.wesl
            .contains("s.emissive = pv_show(pv_rgb, pv_a, pv_mode, in.frag_coord.xy);")
    );
    assert!(c.wesl.contains("fn pv_center(tag: u32)"));
    // The graph's own surface chain is not written: nothing but the thumbnails.
    assert!(!c.wesl.contains("s.base_color = blend"), "{}", c.wesl);
    assert!(
        c.wesl.contains("s.base_color = vec3<f32>(0.0);"),
        "{}",
        c.wesl
    );
    // How each value is drawn, by tag.
    let kinds: Vec<(String, PreviewKind)> = c
        .previews
        .iter()
        .filter_map(|p| match &p.state {
            PreviewState::Ready { kind, .. } => Some((p.node.clone(), *kind)),
            _ => None,
        })
        .collect();
    let want = |n: &str| kinds.iter().find(|(k, _)| k == n).map(|(_, k)| *k);
    assert_eq!(want("uv"), Some(PreviewKind::Vec2));
    assert_eq!(want("sample"), Some(PreviewKind::Vec4));
    assert_eq!(want("blend"), Some(PreviewKind::Vec3));
    assert_eq!(want("lum"), Some(PreviewKind::Scalar));
    assert_eq!(want("post"), Some(PreviewKind::Scalar));
    // The tag of a thumbnail is its place in the request.
    let tags: Vec<(String, u32)> = c.previews.iter().map(|p| (p.node.clone(), p.tag)).collect();
    assert_eq!(tags[0], ("uv".into(), 0));
    assert_eq!(tags[2], ("sample".into(), 2));
}

#[test]
fn a_thumbnail_keeps_the_uv_and_does_not_depend_on_where_its_tile_sits() {
    let c = atlas(&["tiling", "bump"]);
    assert!(c.ok(), "{:#?}", c.diagnostics);
    // The UV input is the tile's own: texture chains show the texture as it is at that step.
    assert!(c.wesl.contains("in.uv"), "{}", c.wesl);
    assert!(!c.wesl.contains("in.uv - "), "{}", c.wesl);
    // The world position is relative to the tile.
    assert!(
        c.wesl.contains("(in.world_position - pv_center(in.tag))"),
        "{}",
        c.wesl
    );
    assert!(!c.wesl.contains("fbm3(in.world_position"), "{}", c.wesl);
}

#[test]
fn a_node_nothing_reads_has_a_thumbnail_and_one_that_cannot_says_why() {
    let c = atlas(&["bump", "out", "wet", "ddx", "nope"]);
    assert!(c.ok(), "{:#?}", c.diagnostics);
    // `bump` feeds nothing, and has a thumbnail anyway.
    assert!(matches!(
        state(&c, "bump"),
        PreviewState::Ready {
            kind: PreviewKind::Scalar,
            chain: PreviewChain::Surface
        }
    ));
    assert!(c.wesl.contains("case 0u:"));
    assert!(unavailable(&c, "out").contains("output node"));
    // An instance reads its default in a thumbnail (the tag is a tile, not a slot).
    assert!(
        matches!(state(&c, "wet"), PreviewState::Ready { .. }),
        "{:?}",
        state(&c, "wet")
    );
    assert!(c.wesl.contains("pv_rgb = vec3<f32>(0.25);"), "{}", c.wesl);
    assert!(!c.wesl.contains("instance_at"), "{}", c.wesl);
    assert!(unavailable(&c, "ddx").contains("derivatives"));
    assert!(unavailable(&c, "nope").contains("no node"));
    // Only the nodes that have a thumbnail have a `case`.
    assert!(!c.wesl.contains("case 1u:"));
    assert!(!c.wesl.contains("case 3u:"));
}

#[test]
fn a_node_that_does_not_type_costs_only_its_own_thumbnail() {
    let mut g = chain();
    // `bump` reads a texture where it wants a vec3: an error on a node nothing reads.
    let bump = g.nodes.iter_mut().find(|n| n.id == "bump").unwrap();
    bump.inputs.set("p", prism_nodes::Wire::from("albedo"));
    // The graph still compiles for real, because nothing reads `bump`.
    let live = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            ..Default::default()
        },
    );
    assert!(live.ok(), "{:#?}", live.diagnostics);
    let c = atlas_of(&g, &["blend", "bump", "post"]);
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert!(matches!(state(&c, "blend"), PreviewState::Ready { .. }));
    assert!(matches!(state(&c, "post"), PreviewState::Ready { .. }));
    let why = unavailable(&c, "bump");
    assert!(!why.is_empty());
    assert!(c.wesl.contains("case 0u:") && c.wesl.contains("case 2u:"));
    assert!(!c.wesl.contains("case 1u:"));
}

#[test]
fn a_vertex_chain_node_and_a_varying_have_no_thumbnail() {
    let g = parse(
        r#"Graph(
    version: 1, kind: Surface, name: "vtx",
    settings: (model: Lit),
    nodes: [
        (id: "lp", op: Input("local_position"), at: (0, 0)),
        (id: "wob", op: Mul, in: (a: From("lp"), b: Const(0.5)), at: (200, 0)),
        (id: "v", op: Varying, in: (v: From("wob")), at: (400, 0)),
        (id: "uv", op: Input("uv"), at: (0, 200)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("v"), emissive: Const((0.0, 0.0, 0.0))), at: (600, 0)),
        (id: "vout", op: VertexOutput, in: (world_position: From("wob")), at: (600, 200)),
    ],
)"#,
    );
    // The graph above is written to find the reasons; if it does not read, the test says so.
    let g = match g {
        Ok(g) => g,
        Err(e) => panic!("{e:?}"),
    };
    let c = atlas_of(&g, &["lp", "wob", "v", "uv"]);
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert!(unavailable(&c, "wob").contains("vertex"));
    assert!(unavailable(&c, "v").contains("Varying"));
    assert!(matches!(state(&c, "uv"), PreviewState::Ready { .. }));
}

#[test]
fn preview_this_node_writes_one_value_into_emissive() {
    let c = compile(
        &chain(),
        &lib(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            mode: Mode::PreviewNode("post".into()),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g7/preview_node_post.wesl", &c.wesl);
    assert!(c.wesl.contains("s.emissive = vec3<f32>("), "{}", c.wesl);
    // No tile, no switch: the material's own sphere, its own coordinates.
    assert!(!c.wesl.contains("switch"), "{}", c.wesl);
    assert!(!c.wesl.contains("pv_center"), "{}", c.wesl);
    // The surface chain the graph writes is not what is drawn.
    assert!(!c.wesl.contains("s.roughness"), "{}", c.wesl);
    assert_eq!(c.previews.len(), 1);
    assert!(c.previews[0].ready());
    // A node nothing reads can be previewed too; an output node cannot.
    let dead = compile(
        &chain(),
        &lib(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            mode: Mode::PreviewNode("bump".into()),
            ..Default::default()
        },
    );
    assert!(dead.ok(), "{:#?}", dead.diagnostics);
    let out = compile(
        &chain(),
        &lib(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            mode: Mode::PreviewNode("out".into()),
            ..Default::default()
        },
    );
    assert!(!out.ok());
    assert!(out.errors().next().unwrap().message.contains("no preview"));
}

#[test]
fn the_compile_of_the_live_graph_is_not_changed_by_the_preview_machinery() {
    let live = compile(
        &chain(),
        &lib(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            ..Default::default()
        },
    );
    assert!(live.ok());
    assert!(live.previews.is_empty());
    assert!(!live.wesl.contains("pv_"), "{}", live.wesl);
    // A node nothing reads is still not written.
    assert!(!live.wesl.contains("fbm3"));
}

/// A light node in the atlas gets the synthesised light, with its world position relative to the
/// tile, next to a surface node and a node of the ambient chain.
#[test]
fn light_and_ambient_nodes_are_tiles_with_a_synthesised_light() {
    let mut s = GraphStore::new();
    s.insert(
        "materials/lights/toon.pgraph",
        graph("g3/lights/toon.pgraph"),
    );
    let g = graph("g3/toon_chain.pgraph");
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/toon_chain.pgraph".into(),
            mode: Mode::Preview(vec!["steps".into(), "tint".into()]),
            store: s,
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert_golden("g7/atlas_toon_chain.wesl", &c.wesl);
    assert!(matches!(
        state(&c, "steps"),
        PreviewState::Ready {
            chain: PreviewChain::Light,
            ..
        }
    ));
    assert!(matches!(
        state(&c, "tint"),
        PreviewState::Ready {
            chain: PreviewChain::Surface,
            ..
        }
    ));
    assert!(
        c.wesl
            .contains("l.world_position = in.world_position - pv_center(in.tag);")
    );
    assert!(
        c.wesl
            .contains("l.L = normalize(vec3<f32>(0.5, 0.8, 0.4));")
    );
    assert!(
        c.wesl.contains("import bevy_prism::light::{LightInput};"),
        "{}",
        c.wesl
    );
    assert!(!c.wesl.contains("fn light("));

    let g = graph("g3/ambient_chain.pgraph");
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/ambient_chain.pgraph".into(),
            mode: Mode::Preview(vec!["blend".into()]),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert!(c.wesl.contains("var a: AmbientInput;"), "{}", c.wesl);
    assert!(
        c.wesl
            .contains("a.world_position = in.world_position - pv_center(in.tag);")
    );
}

/// The light of a light node's thumbnail can come from a uniform: rotating it is a uniform write.
#[test]
fn the_light_can_be_a_param_so_that_rotating_it_costs_no_compile() {
    let g = graph("g3/toon_chain.pgraph");
    let compile_with = |mode: Mode, preview_light: bool| {
        compile(
            &g,
            &lib(),
            &CompileOptions {
                path: "materials/toon_chain.pgraph".into(),
                mode,
                preview_light,
                store: {
                    let mut s = GraphStore::new();
                    s.insert(
                        "materials/lights/toon.pgraph",
                        graph("g3/lights/toon.pgraph"),
                    );
                    s
                },
                ..Default::default()
            },
        )
    };
    for mode in [
        Mode::Preview(vec!["steps".into()]),
        Mode::PreviewNode("steps".into()),
    ] {
        let fixed = compile_with(mode.clone(), false);
        assert!(fixed.ok(), "{:#?}", fixed.diagnostics);
        assert!(
            fixed
                .wesl
                .contains("l.L = normalize(vec3<f32>(0.5, 0.8, 0.4));")
        );
        let live = compile_with(mode, true);
        assert!(live.ok(), "{:#?}", live.diagnostics);
        assert!(
            live.wesl.contains("l.L = toon_chain::params.pv_light;"),
            "{}",
            live.wesl
        );
        assert!(!live.wesl.contains("normalize(vec3<f32>(0.5"));
    }
}

#[allow(dead_code)]
fn _keep(_: NodePreview) {}

/// The example graph of the thumbnails (`graph_editor`'s texture-effect chain): canonical, it
/// compiles, and every node that has a value has a thumbnail.
#[test]
fn the_example_chain_is_canonical_and_every_node_has_a_thumbnail() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bevy_prism/assets/materials/graph_preview/texture_chain.pgraph");
    let text = std::fs::read_to_string(&path).unwrap();
    let g = parse(&text).unwrap();
    let canonical = write(&g);
    if update() && canonical != text {
        std::fs::write(&path, &canonical).unwrap();
        println!("updated {}", path.display());
    } else {
        assert_eq!(canonical, text, "{} is not canonical", path.display());
    }
    let live = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/graph_preview/texture_chain.pgraph".into(),
            ..Default::default()
        },
    );
    assert!(live.ok(), "{:#?}", live.diagnostics);
    let ids: Vec<String> = g
        .nodes
        .iter()
        .filter(|n| !n.op.is_output() && !matches!(n.op, prism_nodes::Op::Property(_)))
        .map(|n| n.id.clone())
        .collect();
    let c = compile(
        &g,
        &lib(),
        &CompileOptions {
            path: "materials/graph_preview/texture_chain.pgraph".into(),
            mode: Mode::Preview(ids.clone()),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:#?}", c.diagnostics);
    assert!(
        c.previews.iter().all(|p| p.ready()),
        "{:?}",
        c.previews.iter().filter(|p| !p.ready()).collect::<Vec<_>>()
    );
    assert_eq!(c.previews.len(), ids.len());
}

/// prism-az1.81: what the 71-node rock graph has for thumbnails when every node is asked for. Of
/// 71 nodes 42 can be drawn; the triplanar nodes and everything downstream of them sample with
/// screen-space derivatives, which a thumbnail cannot, and the output has no value: those 29 have
/// no picture **by design**, which the editor must say, and must not count against the tile budget
/// (it used to cap the request at 32 nodes before knowing, so most boxes ended empty).
#[test]
fn the_rock_graph_has_a_picture_for_42_nodes_and_a_reason_for_the_other_29() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bevy_prism/assets");
    let read = |p: &str| parse(&std::fs::read_to_string(root.join(p)).unwrap()).unwrap();
    let rock = read("materials/rock_graph.pgraph");
    let mut store = GraphStore::new();
    store.insert(
        "materials/lib/wet_grade.pgraph",
        read("materials/lib/wet_grade.pgraph"),
    );
    let ids: Vec<String> = rock.nodes.iter().map(|n| n.id.clone()).collect();
    let c = compile(
        &rock,
        &lib(),
        &CompileOptions {
            path: "materials/rock_graph.pgraph".into(),
            mode: Mode::Preview(ids.clone()),
            store,
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert_eq!(c.previews.len(), 71);
    let ready = c.previews.iter().filter(|p| p.ready()).count();
    assert_eq!(ready, 42);
    let by_derivatives = c
        .previews
        .iter()
        .filter(|p| matches!(&p.state, PreviewState::Unavailable(w) if w.contains("derivatives")))
        .count();
    assert_eq!(by_derivatives, 28, "the triplanar chain");
}
