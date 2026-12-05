//! The node library (proposal §3.2, prism-c9z.2, c9z.3, c9z.31): the **coverage test** (every
//! function of the libraries is a node, hidden, or skipped on purpose), the basic set of §2.4.1
//! as a table (each node is an intrinsic or a library function with `@node`), and the palette.
//!
//!   cargo test -p prism_nodes --test library -- --nocapture

mod common;

use std::collections::BTreeSet;

use common::library::{self, Source};
use prism_nodes::catalog::{self, Source as Origin};
use prism_nodes::{FnStatus, NodeLibrary};

fn scanned() -> NodeLibrary {
    library::scan(&library::all())
}

/// A function with no `@node`, no sidecar entry and no `hide` entry fails the build: that is what
/// keeps the metadata from drifting when a library function changes (c9z.3's acceptance, "every
/// std function is available as a node", as a test).
#[test]
fn every_function_of_the_libraries_is_a_node_hidden_or_skipped_on_purpose() {
    let lib = scanned();
    let mut problems = Vec::new();
    let (mut nodes, mut hidden, mut skipped, mut entry_points) = (0, 0, 0, 0);
    for (module, ..) in library::all() {
        let report = lib.report(module).expect("scanned");
        for f in &report.functions {
            match &f.status {
                FnStatus::Node => nodes += 1,
                FnStatus::Hidden => hidden += 1,
                FnStatus::Skipped(_) => skipped += 1,
                FnStatus::EntryPoint => entry_points += 1,
                FnStatus::Uncovered => problems.push(format!(
                    "{module}::{} (line {}) has no `/// @node`, no sidecar entry and is not in `hide`",
                    f.name, f.line
                )),
            }
        }
        // Everything else the scanner has to say is a mistake in an annotation: an unknown key, a
        // parameter that does not exist, a body that needs `@stage(fragment)`.
        for n in &report.notes {
            if !n.message.starts_with("skipped:") {
                problems.push(format!("{module}: {n}"));
            }
        }
    }
    println!(
        "libraries: {nodes} nodes, {hidden} hidden helpers, {skipped} skipped on purpose, {entry_points} entry points"
    );
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    // The counts of the proposal: 108 functions in the seven modules of `LIBRARY` and 68 particle
    // blocks, plus what this session added.
    let in_modules = |modules: &[Source]| -> usize {
        modules
            .iter()
            .map(|(m, ..)| lib.report(m).unwrap().functions.len())
            .sum()
    };
    assert!(
        in_modules(library::SHADER) >= 108 + 25,
        "{}",
        in_modules(library::SHADER)
    );
    assert_eq!(in_modules(library::PARTICLES), 68);
}

/// What is skipped is what the graph cannot represent (a struct, pointer or array parameter), and
/// the list is pinned: a new function that falls into it is a decision, not an accident.
#[test]
fn what_is_skipped_is_pinned() {
    let lib = scanned();
    let mut skipped: BTreeSet<String> = BTreeSet::new();
    for (module, ..) in library::all() {
        for (name, why) in lib.report(module).unwrap().skipped() {
            assert!(
                why.contains("parameter") || why.contains("returns nothing"),
                "{module}::{name}: {why}"
            );
            skipped.insert(format!("{module}::{name}"));
        }
    }
    let want: BTreeSet<String> = [
        "bevy_prism::light_std::half_lambert",
        "bevy_prism::light_std::lambert",
        "bevy_prism::light_std::specular_ggx",
        "bevy_prism::light_std::standard",
        "bevy_prism::light_std::standard_ambient",
        "bevy_prism::light_std::standard_diffuse",
        "bevy_prism::particles::collide::contact",
        "bevy_prism::shading::brdf::diffuse_color",
        "bevy_prism::shading::brdf::f0",
        "bevy_prism::shading::cloth::ambient",
        "bevy_prism::shading::cloth::light",
        "bevy_prism::shading::cloth::sheen_color",
        "bevy_prism::shading::cloth::sheen_roughness",
        "bevy_prism::shading::foliage::ambient",
        "bevy_prism::shading::foliage::light",
        "bevy_prism::shading::toon::ambient",
        "bevy_prism::shading::toon::light",
    ]
    .map(String::from)
    .into();
    assert_eq!(
        skipped,
        want,
        "skipped now and not before: {:?}; before and not now: {:?}",
        skipped.difference(&want).collect::<Vec<_>>(),
        want.difference(&skipped).collect::<Vec<_>>()
    );
}

/// The light and ambient functions are tagged for G3 (`@stage(light)`, category `Lighting`), the
/// particle blocks for G8 (`compute` or `any`).
#[test]
fn light_and_particle_nodes_are_tagged_for_their_sessions() {
    use prism_nodes::StageReq::*;
    let lib = scanned();
    for sig in lib.iter() {
        let module = sig.split_path().unwrap().0;
        if module.starts_with("bevy_prism::shading::") || module == "bevy_prism::light_std" {
            assert_eq!(sig.meta.category, "Lighting", "{}", sig.path);
            assert!(matches!(sig.stage, Light | Ambient), "{}", sig.path);
        }
        if module.starts_with("bevy_prism::particles::") {
            assert!(
                sig.meta.category.starts_with("Particle"),
                "{}: {}",
                sig.path,
                sig.meta.category
            );
            assert!(matches!(sig.stage, Compute | Any), "{}", sig.path);
        }
    }
    // The fragment-only functions say so: sampling and derivatives, and the scene reads.
    for path in [
        "bevy_prism::uv::triplanar_sample",
        "bevy_prism::uv::normal_from_height",
        "bevy_prism::scene::depth_linear",
        "bevy_prism::scene::normal",
    ] {
        assert_eq!(lib.get(path).unwrap().stage, Fragment, "{path}");
    }
    assert_eq!(
        lib.get("bevy_prism::scene::depth_linear").unwrap().requires,
        [prism_nodes::Requirement::Reads("depth".into())]
    );
}

/// §2.4.1, node by node: each is a compiler intrinsic or a library function with `@node`.
#[test]
fn the_basic_set_of_the_proposal_is_in_the_palette() {
    use Origin::{Intrinsic as I, Library as L};
    let lib = scanned();
    let intrinsic_names: BTreeSet<&str> =
        catalog::intrinsics().iter().map(|i| i.op.name()).collect();
    let l = |p: &str| L(p.to_string());
    let table: &[(&str, &[(&str, Origin)])] = &[
        (
            "Arithmetic",
            &[
                ("Add", I("Add")),
                ("Sub", I("Sub")),
                ("Mul", I("Mul")),
                ("Div", I("Div")),
                ("Mod", I("Mod")),
                ("Neg", I("Neg")),
                ("OneMinus", I("OneMinus")),
                ("Reciprocal", I("Reciprocal")),
                ("Fma", I("Fma")),
                ("Abs", I("Abs")),
                ("Sign", I("Sign")),
                ("Min", I("Min")),
                ("Max", I("Max")),
                ("Clamp", I("Clamp")),
                ("Saturate", I("Saturate")),
            ],
        ),
        (
            "Rounding",
            &[
                ("Floor", I("Floor")),
                ("Ceil", I("Ceil")),
                ("Round", I("Round")),
                ("Trunc", I("Trunc")),
                ("Fract", I("Fract")),
                ("Step", I("Step")),
                ("Posterize", l("bevy_prism::math::posterize")),
            ],
        ),
        (
            "Interpolation and ranges",
            &[
                ("Mix", I("Mix")),
                ("InverseLerp", l("bevy_prism::math::inverse_lerp")),
                ("Remap", l("bevy_prism::math::remap")),
                ("Remap01", l("bevy_prism::math::remap01")),
                ("Smoothstep", I("Smoothstep")),
                ("Smootherstep", l("bevy_prism::math::smootherstep")),
            ],
        ),
        (
            "Powers and logs",
            &[
                ("Pow", I("Pow")),
                ("Sqrt", I("Sqrt")),
                ("InverseSqrt", I("InverseSqrt")),
                ("Exp", I("Exp")),
                ("Exp2", I("Exp2")),
                ("Log", I("Log")),
                ("Log2", I("Log2")),
            ],
        ),
        (
            "Trigonometry",
            &[
                ("Sin", I("Sin")),
                ("Cos", I("Cos")),
                ("Tan", I("Tan")),
                ("Asin", I("Asin")),
                ("Acos", I("Acos")),
                ("Atan", I("Atan")),
                ("Atan2", I("Atan2")),
                ("Sinh", I("Sinh")),
                ("Cosh", I("Cosh")),
                ("Tanh", I("Tanh")),
                ("Degrees", I("Degrees")),
                ("Radians", I("Radians")),
            ],
        ),
        (
            "Vectors",
            &[
                ("Dot", I("Dot")),
                ("Cross", I("Cross")),
                ("Length", I("Length")),
                ("LengthSquared", l("bevy_prism::math::length_squared")),
                ("Distance", I("Distance")),
                ("Normalize", I("Normalize")),
                ("Reflect", I("Reflect")),
                ("Refract", I("Refract")),
                ("FaceForward", I("FaceForward")),
                ("Project", l("bevy_prism::math::project")),
            ],
        ),
        (
            "Matrices",
            &[
                ("Transpose", I("Transpose")),
                ("Determinant", I("Determinant")),
                ("Inverse3", l("bevy_prism::math::inverse3")),
                ("MakeMatrix", I("MakeMatrix")),
                ("SplitMatrix", I("SplitMatrix")),
            ],
        ),
        (
            "Combining and splitting",
            &[
                ("Combine", I("Combine")),
                ("Split", I("Split")),
                ("Append", I("Append")),
                ("Swizzle", I("Swizzle")),
                ("Cast", I("Cast")),
                ("ToInt", I("ToInt")),
                ("Bitcast", I("Bitcast")),
            ],
        ),
        (
            "Logic and choice",
            &[
                ("Compare", I("Compare")),
                ("And", I("And")),
                ("Or", I("Or")),
                ("Not", I("Not")),
                ("Any", I("Any")),
                ("All", I("All")),
                ("Select", I("Select")),
            ],
        ),
        (
            // `Color` is a `Const` of `Rgba(..)`: the swatch is the editor's, the file's value is
            // a linear color.
            "Constants",
            &[
                ("Const", I("Const")),
                ("Pi", I("Pi")),
                ("Tau", I("Tau")),
                ("E", I("E")),
                ("Golden", I("Golden")),
            ],
        ),
        (
            "Rotation and space",
            &[
                ("Rotate2D", l("bevy_prism::math::rotate2")),
                ("RotateAxis", l("bevy_prism::math::rotate_axis")),
                ("RotateX", l("bevy_prism::math::rotate_x")),
                ("RotateY", l("bevy_prism::math::rotate_y")),
                ("RotateZ", l("bevy_prism::math::rotate_z")),
                ("Transform", I("Transform")),
            ],
        ),
        (
            "Derivatives",
            &[
                ("Ddx", I("Ddx")),
                ("Ddy", I("Ddy")),
                ("Fwidth", I("Fwidth")),
            ],
        ),
        (
            "Time and view",
            &[
                ("Time", I("Time")),
                ("SinTime", I("SinTime")),
                ("DeltaTime", l("bevy_prism::scene::delta_time")),
                ("ViewDirection", I("ViewDirection")),
                ("CameraPosition", l("bevy_prism::scene::camera_position")),
                ("ScreenPosition", I("ScreenPosition")),
                ("Fresnel", I("Fresnel")),
            ],
        ),
        (
            "Color",
            &[
                ("Luminance", l("bevy_prism::color::luminance")),
                ("RgbToHsv", l("bevy_prism::color::rgb_to_hsv")),
                ("HsvToRgb", l("bevy_prism::color::hsv_to_rgb")),
                ("SrgbToLinear", l("bevy_prism::color::srgb_to_linear")),
                ("LinearToSrgb", l("bevy_prism::color::linear_to_srgb")),
                ("OklabMix", l("bevy_prism::color::oklab_mix")),
                ("Blackbody", l("bevy_prism::color::blackbody")),
                ("Blend(multiply)", l("bevy_prism::color::blend_multiply")),
                ("Blend(screen)", l("bevy_prism::color::blend_screen")),
                ("Blend(overlay)", l("bevy_prism::color::blend_overlay")),
                (
                    "Blend(soft light)",
                    l("bevy_prism::color::blend_soft_light"),
                ),
                ("Blend(add)", l("bevy_prism::color::blend_add")),
                ("Blend(subtract)", l("bevy_prism::color::blend_subtract")),
                (
                    "Blend(difference)",
                    l("bevy_prism::color::blend_difference"),
                ),
                ("Blend(darken)", l("bevy_prism::color::blend_darken")),
                ("Blend(lighten)", l("bevy_prism::color::blend_lighten")),
            ],
        ),
        (
            "Normals",
            &[
                ("NormalBlend(Rnm)", l("bevy_prism::uv::normal_blend_rnm")),
                (
                    "NormalBlend(Whiteout)",
                    l("bevy_prism::uv::normal_blend_whiteout"),
                ),
                ("NormalStrength", l("bevy_prism::uv::normal_strength")),
                ("NormalFromHeight", l("bevy_prism::uv::normal_from_height")),
                ("UnpackNormal", l("bevy_prism::uv::unpack_normal")),
                ("TriplanarWhiteout", l("bevy_prism::uv::triplanar_whiteout")),
            ],
        ),
        (
            "UV",
            &[
                ("TilingOffset", l("bevy_prism::uv::tiling_offset")),
                ("RotateUv", l("bevy_prism::uv::rotate_uv")),
                ("Polar", l("bevy_prism::uv::polar")),
                ("Flipbook", l("bevy_prism::uv::flipbook_uv")),
                ("ParallaxOffset", l("bevy_prism::uv::parallax_offset")),
                ("Triplanar", l("bevy_prism::uv::triplanar_sample")),
            ],
        ),
    ];
    let mut count = 0;
    for (group, nodes) in table {
        for (name, origin) in *nodes {
            match origin {
                I(op) => assert!(
                    intrinsic_names.contains(op),
                    "{group}: `{name}` should be the intrinsic `{op}`, which has no catalog entry"
                ),
                L(path) => {
                    let sig = lib.get(path).unwrap_or_else(|| {
                        panic!("{group}: `{name}` should be the library function `{path}`, which is not a node")
                    });
                    assert!(
                        !sig.meta.title.is_empty() && !sig.meta.category.is_empty(),
                        "{path}"
                    );
                }
            }
            count += 1;
        }
    }
    println!("§2.4.1: {count} nodes, each an intrinsic or a library function with @node");
    assert!(count >= 120, "{count}");
}

/// The palette is the intrinsics and the library together; every op of the model is in it.
#[test]
fn the_palette_lists_every_node_by_category() {
    let lib = scanned();
    let palette = catalog::palette(&lib);
    let counts = catalog::count_by_category(&palette);
    let intrinsics = palette
        .iter()
        .filter(|e| matches!(e.source, Origin::Intrinsic(_)))
        .count();
    println!(
        "palette: {} nodes ({intrinsics} intrinsics, {} library functions)",
        palette.len(),
        palette.len() - intrinsics
    );
    for (category, n) in &counts {
        println!("  {category}: {n}");
    }
    assert!(
        palette.len() >= 200,
        "the proposal promises about 200 nodes; there are {}",
        palette.len()
    );
    // Every op is filed (the unit test of `catalog` checks it too; this is the user's view).
    let titles: BTreeSet<&str> = palette.iter().map(|e| e.title.as_str()).collect();
    for name in catalog::palette_op_names() {
        assert!(titles.contains(name), "{name}");
    }
    // No two library nodes share a title in a category (the palette search would show twins).
    let mut seen = BTreeSet::new();
    for e in palette
        .iter()
        .filter(|e| matches!(e.source, Origin::Library(_)))
    {
        assert!(
            seen.insert((&e.category, &e.title)),
            "twin: {} / {}",
            e.category,
            e.title
        );
    }
}

/// A sidecar's `renamed_from` migrates a graph that still calls the old name (a warning on the
/// node, the new function in the text), and `@node(deprecated = ..)` warns with its reason.
#[test]
fn a_renamed_function_is_migrated_and_a_deprecated_one_warns() {
    use prism_nodes::{CompileOptions, Graph, Kind, Node, Op, Wire, compile};
    let mut lib = NodeLibrary::empty();
    lib.scan_module(
        "game::n",
        "/// @node(deprecated = \"use `b2`\")\nfn a(x: f32) -> f32 { return x; }\n/// @node\nfn b2(x: f32) -> f32 { return x; }\n",
        Some(r#"Nodes(module: "game::n", nodes: [(fn: "b2", renamed_from: "b")])"#),
    )
    .unwrap();
    let mut g = Graph::new("t", Kind::Surface);
    g.nodes = vec![
        Node::new("old", Op::Call("game::n::b".into()))
            .with("x", Wire::Const(prism_nodes::Lit::F32(0.5))),
        Node::new("dep", Op::Call("game::n::a".into())).with("x", Wire::from("old")),
        Node::new("out", Op::SurfaceOutput).with("roughness", Wire::from("dep")),
    ];
    let c = compile(&g, &lib, &CompileOptions::default());
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.wesl.contains("import game::n::{a, b2};"), "{}", c.wesl);
    assert!(c.wesl.contains("a(b2_2)"), "{}", c.wesl);
    let warnings: Vec<&str> = c.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("`game::n::b` was renamed to `game::n::b2`")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("`game::n::a` is deprecated: use `b2`")),
        "{warnings:?}"
    );
    // The graph itself is untouched: the migration is in memory.
    assert_eq!(g.node("old").unwrap().op, Op::Call("game::n::b".into()));
}

/// `docs/guide/shader-graph-nodes.md` is generated from the catalog and the annotations: this
/// fails when it is not current (`PRISM_UPDATE_GOLDEN=1` rewrites it).
#[test]
fn the_node_reference_is_current() {
    let text = catalog::reference_markdown(&scanned());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/guide/shader-graph-nodes.md");
    if common::update() {
        if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) {
            std::fs::write(&path, &text).expect("write the reference");
            println!("updated {}", path.display());
        }
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == text,
        "docs/guide/shader-graph-nodes.md is not current: run `PRISM_UPDATE_GOLDEN=1 cargo test -p prism_nodes --test library`"
    );
}
