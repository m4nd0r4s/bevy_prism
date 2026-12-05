//! The node library as a resource (prism-c9z.2, c9z.31; proposal §3.2): the built-in libraries are
//! in it before any graph loads, a user function with `/// @node` shows up on the next frame and
//! the compiler adds its import (c9z.2's acceptance), an edit of the module updates the library
//! and recompiles the graphs that call it, a module outside the roots is scanned only when a
//! graph imports it, and the registered modules (the particle blocks, a game's own) are scanned
//! too.
//!
//!   cargo test -p prism_asset --features graph --test graph_nodes -- --nocapture --test-threads=1

mod graph_common;

use bevy::prelude::*;
use graph_common::*;
use prism_asset::{NodeLibrary, NodeLibrarySettings, RescanNodeRoots};
use prism_shader::GeneratedModulesAppExt;
use prism_test::GpuTestContext;

const TERRAIN: &str = "// A user module in a root folder.

/// Erodes a height: the slope of the terrain wears it down.
/// @node(category = \"Terrain\", name = \"Erosion\", keywords = \"rain, wear\")
/// @param(h, range = 0..1)
/// @param(strength, range = 0..1, default = 0.3)
fn erode_height(h: f32, strength: f32) -> f32 {
    return h - h * h * strength;
}

fn helper(h: f32) -> f32 {
    return h;
}
";

const USES_TERRAIN: &str = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "uses_terrain",
    host: None,
    settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [
        Param(name: "gain", ty: F32, default: 1.0),
    ],
    nodes: [
        (id: "erode", op: Call("package::shaders::nodes::terrain::erode_height"), in: (h: From("gain")), at: (0, 0)),
        (id: "gain", op: Property("gain"), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("erode")), at: (0, 0)),
    ],
)
"#;

fn harness(name: &str, files: &[(&str, &str)]) -> Option<(GpuTestContext, prism_test::HotAssets)> {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    hot(
        name,
        move |fs| {
            for (p, t) in &files {
                fs.write(p, t);
            }
        },
        |_| {},
    )
}

fn library(gpu: &GpuTestContext) -> NodeLibrary {
    gpu.world().resource::<NodeLibrary>().clone()
}

fn loads(gpu: &GpuTestContext, graph: &str) -> u32 {
    registry(gpu).seen(graph).map_or(0, |s| s.shader_loads)
}

/// The built-in libraries are scanned when the plugin is built: no graph can load before them,
/// whatever the order of the plugins.
#[test]
fn the_built_in_libraries_are_in_the_library_from_the_start() {
    let Some((gpu, _)) = harness("builtin", &[]) else {
        return;
    };
    let lib = library(&gpu);
    let snapshot = lib.snapshot();
    assert!(lib.len() >= 150, "{}", lib.len());
    for path in [
        "bevy_prism::noise::fbm3",
        "bevy_prism::uv::triplanar_sample",
        "bevy_prism::math::posterize",
        "bevy_prism::color::blend_overlay",
        "bevy_prism::scene::depth_linear",
        "bevy_prism::light_std::fresnel_schlick",
    ] {
        assert!(snapshot.get(path).is_some(), "{path}");
    }
    // `register_wesl_module` brought the others too: the helpers hidden by a sidecar are not nodes.
    assert!(snapshot.get("bevy_prism::noise::cell_hash2").is_none());
    assert!(snapshot.is_hidden("bevy_prism::noise::cell_hash2"));
    // The scans found nothing to complain about in the built-in modules.
    for (module, notes) in lib.notes() {
        for n in notes {
            assert!(n.message.starts_with("skipped:"), "{module}: {n}");
        }
    }
    assert!(lib.errors().is_empty(), "{:?}", lib.errors());
}

/// c9z.2's acceptance: a function of the user's `.wesl` with `/// @node` is a node, and a graph
/// that calls it gets the import.
#[test]
fn a_user_function_becomes_a_node_and_the_compiler_imports_it() {
    let Some((mut gpu, _)) = harness(
        "user_node",
        &[
            ("shaders/nodes/terrain.wesl", TERRAIN),
            ("materials/uses_terrain.pgraph", USES_TERRAIN),
        ],
    ) else {
        return;
    };
    // A few frames: the startup task lists the root, the files load, the events scan them.
    let lib = library(&gpu);
    gpu.update_until("the user node to appear", 600, |w| {
        w.resource::<NodeLibrary>()
            .get("package::shaders::nodes::terrain::erode_height")
            .is_some()
    });
    let sig = lib
        .get("package::shaders::nodes::terrain::erode_height")
        .unwrap();
    assert_eq!(sig.meta.title, "Erosion");
    assert_eq!(sig.meta.category, "Terrain");
    assert_eq!(sig.meta.keywords, ["rain", "wear"]);
    assert_eq!(sig.inputs.len(), 2);
    assert_eq!(sig.inputs[1].name, "strength");
    assert_eq!(sig.inputs[1].range, Some((0.0, 1.0)));
    assert!(sig.meta.description.starts_with("Erodes a height"));
    // `helper` has no `@node`: not a node.
    assert!(
        lib.get("package::shaders::nodes::terrain::helper")
            .is_none()
    );

    // The graph that calls it compiles and imports it (the default of `strength` is the port's).
    let h: Handle<Shader> = load(&mut gpu, "materials/uses_terrain.pgraph");
    let text = gpu
        .world()
        .resource::<Assets<Shader>>()
        .get(&h)
        .unwrap()
        .source
        .as_str()
        .to_string();
    assert!(
        text.contains("import package::shaders::nodes::terrain::erode_height;"),
        "{text}"
    );
    assert!(
        text.contains("erode_height(uses_terrain::params.gain, 0.3)"),
        "{text}"
    );
    assert!(
        diagnostics(&gpu)
            .of("materials/uses_terrain.pgraph")
            .is_empty(),
        "{:?}",
        diagnostics(&gpu)
    );
}

/// Editing the module updates the library on the next frame, and the graph that calls the
/// function compiles again with the new port.
#[test]
fn editing_a_user_node_updates_the_library_and_recompiles_its_graphs() {
    let Some((mut gpu, fs)) = harness(
        "edit_user_node",
        &[
            ("shaders/nodes/terrain.wesl", TERRAIN),
            ("materials/uses_terrain.pgraph", USES_TERRAIN),
        ],
    ) else {
        return;
    };
    let h: Handle<Shader> = load(&mut gpu, "materials/uses_terrain.pgraph");
    let path = "package::shaders::nodes::terrain::erode_height";
    let before = loads(&gpu, "materials/uses_terrain.pgraph");
    let generation = library(&gpu).generation();

    // A new port with a default, and a second node in the module.
    let edited = TERRAIN
        .replace(
            "fn erode_height(h: f32, strength: f32) -> f32 {\n    return h - h * h * strength;\n}",
            "/// @param(floor, default = 0.1)\nfn erode_height(h: f32, strength: f32, floor: f32) -> f32 {\n    return max(h - h * h * strength, floor);\n}\n\n/// @node\nfn deposit(h: f32) -> f32 {\n    return h + 0.1;\n}",
        );
    assert_ne!(edited, TERRAIN);
    fs.modify("shaders/nodes/terrain.wesl", &edited);
    gpu.update_until("the library to see the new port", 600, |w| {
        w.resource::<NodeLibrary>()
            .get(path)
            .is_some_and(|s| s.inputs.len() == 3)
    });
    let lib = library(&gpu);
    assert!(lib.generation() > generation);
    assert_eq!(lib.get(path).unwrap().inputs[2].name, "floor");
    assert!(
        lib.get("package::shaders::nodes::terrain::deposit")
            .is_some(),
        "a new function is a new node"
    );
    // The graph compiled again, with the port's default.
    gpu.update_until("the graph to recompile", 600, |w| {
        w.resource::<prism_asset::GraphRegistry>()
            .seen("materials/uses_terrain.pgraph")
            .is_some_and(|s| s.shader_loads > before && s.wesl.contains("0.3, 0.1)"))
    });
    let text = gpu
        .world()
        .resource::<Assets<Shader>>()
        .get(&h)
        .unwrap()
        .source
        .as_str()
        .to_string();
    assert!(
        text.contains("erode_height(uses_terrain::params.gain, 0.3, 0.1)"),
        "{text}"
    );

    // A function that stops being a node (its `@node` removed) leaves the library, and the graph
    // that still calls it says so with a `graph::node` error, not a naga one.
    let without = edited.replace(
        "/// @node(category = \"Terrain\", name = \"Erosion\", keywords = \"rain, wear\")\n",
        "",
    );
    assert_ne!(without, edited);
    let before = loads(&gpu, "materials/uses_terrain.pgraph");
    fs.modify("shaders/nodes/terrain.wesl", &without);
    gpu.update_until("the node to leave the library", 600, |w| {
        w.resource::<NodeLibrary>().get(path).is_none()
    });
    gpu.update_until("the graph to fail", 600, |w| {
        w.resource::<prism_asset::GraphRegistry>()
            .seen("materials/uses_terrain.pgraph")
            .is_some_and(|s| s.shader_loads > before)
    });
    gpu.update_n(3);
    let d = diagnostics(&gpu);
    assert!(
        d.of("materials/uses_terrain.pgraph")
            .iter()
            .any(|x| x.code == "graph::node" && x.message.contains("erode_height")),
        "{d:?}"
    );
}

/// A `.wesl` created in a root after startup is picked up by a rescan (the asset events cover
/// edits of files that are already loaded, not new files).
#[test]
fn a_file_created_later_in_a_root_is_found_by_a_rescan() {
    let Some((mut gpu, fs)) = harness("rescan", &[("shaders/nodes/terrain.wesl", TERRAIN)]) else {
        return;
    };
    gpu.update_until("terrain", 600, |w| {
        w.resource::<NodeLibrary>()
            .get("package::shaders::nodes::terrain::erode_height")
            .is_some()
    });
    fs.write(
        "shaders/nodes/later.wesl",
        "/// @node(category = \"Later\")\nfn later(x: f32) -> f32 { return x; }\n",
    );
    gpu.world_mut().write_message(RescanNodeRoots);
    gpu.update_until("the new file to be scanned", 600, |w| {
        w.resource::<NodeLibrary>()
            .get("package::shaders::nodes::later::later")
            .is_some()
    });
    // Changing the roots also rescans: a folder that did not exist is looked at now.
    fs.write(
        "extra/mine.wesl",
        "/// @node\nfn mine(x: f32) -> f32 { return x; }\n",
    );
    gpu.world_mut()
        .resource_mut::<NodeLibrarySettings>()
        .roots
        .push("extra".into());
    gpu.update_until("the new root to be scanned", 600, |w| {
        w.resource::<NodeLibrary>()
            .get("package::extra::mine::mine")
            .is_some()
    });
}

/// A module outside the roots is not scanned until a graph imports it; then it is, and editing it
/// updates the library like any other.
#[test]
fn a_module_outside_the_roots_is_scanned_when_a_graph_imports_it() {
    let Some((mut gpu, fs)) = harness("outside", &[]) else {
        return;
    };
    // `uses_lib.pgraph` and `shade_lib.wesl` are test assets, in `materials/`: not a root.
    let shade = "package::materials::shade_lib::shade";
    gpu.update_n(10);
    assert!(
        library(&gpu).get(shade).is_none(),
        "outside the roots, not imported yet"
    );
    let _h: Handle<Shader> = load(&mut gpu, "materials/uses_lib.pgraph");
    assert!(library(&gpu).get(shade).is_some(), "imported by a graph");
    let src = fs.read("materials/shade_lib.wesl").unwrap();
    fs.modify(
        "materials/shade_lib.wesl",
        &src.replace("fn shade(x: f32) -> f32", "fn shade(x: f32, k: f32) -> f32"),
    );
    gpu.update_until("the library to see the edit", 600, |w| {
        w.resource::<NodeLibrary>()
            .get(shade)
            .is_some_and(|s| s.inputs.len() == 2)
    });
}

/// A module registered with `register_wesl_module` (and its sidecar) is scanned: the particle
/// blocks and a game's own modules are nodes without a file.
#[test]
fn registered_modules_are_scanned_and_rescanned() {
    let Some((mut gpu, _)) = harness("registered", &[]) else {
        return;
    };
    let module = "game::fx";
    gpu.app().register_wesl_module(
        module,
        "/// @node(category = \"FX\")\nfn glow(x: f32) -> f32 { return x * 2.0; }\n\nfn hidden_helper(x: f32) -> f32 { return x; }\n",
    );
    gpu.app().register_wesl_sidecar(
        module,
        r#"Nodes(module: "game::fx", hide: ["hidden_helper"])"#,
    );
    gpu.update_n(2);
    let lib = library(&gpu);
    let sig = lib
        .get("game::fx::glow")
        .expect("registered module is scanned");
    assert_eq!(sig.meta.category, "FX");
    assert!(lib.snapshot().is_hidden("game::fx::hidden_helper"));
    // Registering the module again with another source rescans it.
    gpu.app().register_wesl_module(
        module,
        "/// @node(category = \"FX\")\nfn glow(x: f32, power: f32) -> f32 { return x * power; }\n",
    );
    gpu.update_n(2);
    assert_eq!(library(&gpu).get("game::fx::glow").unwrap().inputs.len(), 2);
}

/// A syntax error in a module keeps the module's last good nodes and is reported.
#[test]
fn a_broken_module_keeps_its_last_good_nodes() {
    let Some((mut gpu, fs)) = harness("broken", &[("shaders/nodes/terrain.wesl", TERRAIN)]) else {
        return;
    };
    let path = "package::shaders::nodes::terrain::erode_height";
    gpu.update_until("terrain", 600, |w| {
        w.resource::<NodeLibrary>().get(path).is_some()
    });
    fs.modify(
        "shaders/nodes/terrain.wesl",
        "fn erode_height(h: f32 -> f32 {",
    );
    let module = "package::shaders::nodes::terrain";
    gpu.update_until("the error", 600, |w| {
        w.resource::<NodeLibrary>().errors().contains_key(module)
    });
    assert!(
        library(&gpu).get(path).is_some(),
        "the last good version stays"
    );
    // The Problems list and the overlay see it (prism-c9z.40): at the file and line of the module,
    // once, as a `ShaderError`.
    gpu.update_n(3);
    let problems = prism_asset::library_problems(&library(&gpu));
    let p = problems
        .iter()
        .find(|p| !p.note && p.module == module)
        .expect("the error is a library problem");
    assert_eq!(p.file, "shaders/nodes/terrain.wesl");
    assert!(p.line >= 1, "{p:?}");
    let raised: Vec<_> = errors(&gpu)
        .into_iter()
        .filter(|d| d.code.as_deref() == Some("node::scan"))
        .collect();
    assert_eq!(raised.len(), 1, "raised once: {raised:?}");
    assert_eq!(
        raised[0].file.as_deref(),
        Some("shaders/nodes/terrain.wesl")
    );
    assert_eq!(raised[0].line, Some(p.line as u32));
    // Fixing it clears the error.
    fs.modify("shaders/nodes/terrain.wesl", TERRAIN);
    gpu.update_until("the fix", 600, |w| {
        !w.resource::<NodeLibrary>().errors().contains_key(module)
    });
}

/// A graph with `Transform` nodes through the real pipeline (the imports of `bevy_prism::scene`
/// resolve, naga and the gate accept the text, the camera's matrices are the ones the transform
/// uses): the round trips world, view, world and world, clip, world draw the same as a black
/// material (a residual of zero), and a graph whose round trip is broken on purpose does not.
#[test]
fn transform_through_view_and_clip_space_is_the_identity_on_screen() {
    fn probe(name: &str, view_back: &str) -> String {
        format!(
            r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "{name}",
    host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: false, shadows: false),
    properties: [],
    nodes: [
        (id: "pos", op: Input("world_position"), at: (0, 0)),
        (id: "view", op: Transform(World, View, Position), in: (v: From("pos")), at: (0, 0)),
        (id: "back", op: {view_back}, at: (0, 0)),
        (id: "clip", op: Transform(World, Clip, Position), in: (v: From("pos")), at: (0, 0)),
        (id: "unclip", op: Transform(Clip, World, Position), in: (v: From("clip")), at: (0, 0)),
        (id: "d1", op: Sub, in: (a: From("back"), b: From("pos")), at: (0, 0)),
        (id: "d2", op: Sub, in: (a: From("unclip"), b: From("pos")), at: (0, 0)),
        (id: "a1", op: Abs, in: (x: From("d1")), at: (0, 0)),
        (id: "a2", op: Abs, in: (x: From("d2")), at: (0, 0)),
        (id: "sum", op: Add, in: (a: From("a1"), b: From("a2")), at: (0, 0)),
        (id: "res", op: Mul, in: (a: From("sum"), b: Const(50.0)), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("res")), at: (0, 0)),
    ],
)
"#
        )
    }
    let black = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "black",
    host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: false, shadows: false),
    properties: [],
    nodes: [
        (id: "out", op: SurfaceOutput, in: (base_color: Const((0.0, 0.0, 0.0))), at: (0, 0)),
    ],
)
"#;
    let a = probe(
        "round_trip",
        r#"Transform(View, World, Position), in: (v: From("view"))"#,
    );
    let b = probe("broken", r#"Mul, in: (a: From("view"), b: Const(0.9))"#);
    let Some((mut gpu, _)) = harness(
        "transform_render",
        &[
            ("materials/round_trip.pgraph", &a),
            ("materials/broken.pgraph", &b),
            ("materials/black.pgraph", black),
        ],
    ) else {
        return;
    };
    let mut shot = |path: &str| {
        let h = load::<prism_asset::DynamicSurfaceMaterial>(&mut gpu, path);
        let (_s, img) = dyn_sphere(&mut gpu, &h);
        img
    };
    let round_trip = shot("materials/round_trip.pgraph");
    let broken = shot("materials/broken.pgraph");
    let black = shot("materials/black.pgraph");
    assert!(
        errors(&gpu).is_empty(),
        "the graphs compile and the pipelines build: {:?}",
        errors(&gpu)
    );
    // The sphere is the disc at the center of the capture (the scene around it is lit and moves
    // a little from one capture to the next).
    let sphere_max = |img: &prism_test::Rgba8Image| {
        let (cx, cy) = (img.width as i32 / 2, img.height as i32 / 2);
        let mut max = 0u8;
        for y in 0..img.height as i32 {
            for x in 0..img.width as i32 {
                if (x - cx).pow(2) + (y - cy).pow(2) <= 25 * 25 {
                    let p = img.pixel(x as u32, y as u32);
                    max = max.max(p[0]).max(p[1]).max(p[2]);
                }
            }
        }
        max
    };
    assert_eq!(sphere_max(&black), 0, "the black material is black");
    assert!(
        sphere_max(&round_trip) <= 1,
        "the round trips are the identity: the residual is {}/255",
        sphere_max(&round_trip)
    );
    assert!(
        sphere_max(&broken) >= 40,
        "a round trip broken on purpose is not black ({}): the probe works",
        sphere_max(&broken)
    );
}
