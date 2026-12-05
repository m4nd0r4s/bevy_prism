//! Subgraphs and lighting of the shader graph (proposal §3.3, §3.5; session G3, prism-c9z.4,
//! c9z.15, c9z.33, c9z.38).
//!
//! - **CPU, no GPU**: every golden of `prism_nodes/tests/golden/g3` (a subgraph, a light chain, an
//!   ambient chain, a shared light graph, `Custom` forwarding, the previews) composes and validates
//!   with naga against the real `surface@1`, `light@1` and BRDF modules.
//! - **GPU**: one subgraph reused in two materials with different layouts, and editing it
//!   recompiles both; the `Toon` model chosen on the output, `Custom` forwarding and the same
//!   toon light authored as nodes draw the same pixels (`Tolerance::Exact`); the plain
//!   `StandardLight` graph is `Lit`; a painterly and a rim light respond to the light direction.
//!
//!   cargo test -p prism_asset --features graph --test graph_lighting -- --nocapture

mod graph_common;

use std::path::PathBuf;

use bevy::prelude::*;
use graph_common::*;
use prism_asset::chain::ChainFile;
use prism_asset::dynamic::{GraphSeed, build_dynamic_with_graph};
use prism_asset::prelude::*;
use prism_material::codegen::varyings::reflect_user_module;
use prism_material::{LIGHT_MODULE, LIGHT_WESL, SURFACE_MODULE, SURFACE_WESL};
use prism_nodes::{CompileOptions, Graph, GraphStore, Mode, compile, layout_properties, parse};
use prism_shader::library::LIBRARY;
use prism_shader::{GeneratedModules, ShaderDefVal, reflect};
use prism_test::{
    GpuTestContext, HotAssets, ImageDiff, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    golden::golden_dir, row_materials,
};

fn golden_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../prism_nodes/tests/golden/g3")
        .join(rel)
}

fn example_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../bevy_prism/assets")
        .join(rel)
}

fn text(p: PathBuf) -> String {
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn library() -> prism_nodes::NodeLibrary {
    (*prism_asset::NodeLibrary::with_builtin().snapshot()).clone()
}

// ---------------------------------------------------------------------------
// CPU: composes and validates with naga
// ---------------------------------------------------------------------------

/// The store the g3 goldens need, by the asset paths they use.
fn g3_store() -> GraphStore {
    let mut s = GraphStore::new();
    for (path, rel) in [
        ("materials/lib/wet_grade.pgraph", "lib/wet_grade.pgraph"),
        ("materials/lights/toon.pgraph", "lights/toon.pgraph"),
    ] {
        s.insert(path, parse(&text(golden_path(rel))).unwrap());
    }
    s.insert_light_module(
        prism_nodes::store::light_module(
            "materials/toon_light.wesl",
            &text(golden_path("toon_light.wesl")),
        )
        .unwrap(),
    );
    s
}

/// The dynamic material a graph defines (with the shared light graph's properties merged in).
fn material_of(g: &Graph, store: &GraphStore, path: &str) -> prism_asset::DynamicSurfaceMaterial {
    let mut g = g.clone();
    g.properties = layout_properties(&g, store, path).unwrap_or_else(|d| panic!("{d}"));
    let seed = GraphSeed::from_graph(&g, path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let chain = [ChainFile {
        path: path.to_string().into(),
        src: format!("( graph: {path:?} )"),
    }];
    build_dynamic_with_graph(&chain, &mut |_| Handle::default(), &seed).unwrap()
}

/// A fragment entry that calls the hooks (a user module has no entry point, and composition
/// keeps only what an entry point reaches), `light()` and `ambient()` included.
fn probe(wesl: &str) -> String {
    let hooks = reflect_user_module(wesl).unwrap_or_else(|e| panic!("{e}\n{wesl}"));
    let mut text = String::from(
        "import bevy_prism::light::{LightInput as ProbeLight, AmbientInput as ProbeAmbient};\n",
    );
    text.push_str(wesl);
    text.push('\n');
    text.push_str("@group(0) @binding(0) var<storage, read_write> probe_out: array<vec4<f32>>;\n");
    text.push_str(
        "@fragment fn probe_main() -> @location(0) vec4<f32> {\n    var si: SurfaceInput;\n",
    );
    if hooks.vertex_hook {
        text.push_str("    var vi: VertexInput;\n");
        if hooks.varyings.is_empty() {
            text.push_str("    let vo = vertex(vi);\n    let s = surface(si);\n");
        } else {
            text.push_str("    var vv: Varyings;\n    let vo = vertex(vi, &vv);\n    let s = surface(si, vv);\n");
        }
        text.push_str("    probe_out[0] = vec4<f32>(vo.world_position, 1.0);\n");
    } else {
        text.push_str("    let s = surface(si);\n");
    }
    text.push_str("    var c = s.base_color + s.emissive;\n");
    if wesl.contains("fn light(") {
        text.push_str("    var li: ProbeLight;\n    li.N = vec3<f32>(0.0, 1.0, 0.0);\n    li.L = vec3<f32>(0.0, 1.0, 0.0);\n    li.radiance = vec3<f32>(1.0);\n    li.shadow = 1.0;\n    c += light(li, s);\n");
    }
    if wesl.contains("fn ambient(") {
        text.push_str("    var ai: ProbeAmbient;\n    ai.N = vec3<f32>(0.0, 1.0, 0.0);\n    ai.diffuse_occlusion = vec3<f32>(1.0);\n    c += ambient(ai, s);\n");
    }
    text.push_str("    return vec4<f32>(c, s.alpha) + s.custom;\n}\n");
    text
}

/// Composes and validates `wesl` for every combination of the shader defs of the material.
fn validate(
    name: &str,
    g: &Graph,
    store: &GraphStore,
    wesl: &str,
    extra: &[(&str, &str)],
) -> usize {
    let path = format!("materials/{name}.pgraph");
    let m = material_of(g, store, &path);
    let def = m.def();
    let (module, source) = def.generated_module();
    let mut defs: Vec<String> = def
        .variants
        .iter()
        .map(|v| v.name.to_ascii_uppercase())
        .chain(
            def.textures
                .iter()
                .map(|t| format!("HAS_{}", t.name.to_ascii_uppercase())),
        )
        .collect();
    defs.sort();
    let brdf = prism_material::shading::SHADING_MODULES
        .iter()
        .find(|(m, _)| *m == "bevy_prism::shading::brdf")
        .expect("the brdf module");
    let mut n = 0;
    for mask in 0u32..(1 << defs.len()) {
        let mut shader_defs: Vec<ShaderDefVal> = vec![ShaderDefVal::UInt(
            "MATERIAL_BIND_GROUP".into(),
            prism_material::MATERIAL_BIND_GROUP,
        )];
        shader_defs.extend(
            defs.iter()
                .enumerate()
                .map(|(i, d)| ShaderDefVal::Bool(d.clone().into(), mask & (1 << i) != 0)),
        );
        let mut shaders = Assets::<Shader>::default();
        let mut modules = GeneratedModules::default();
        modules.register(&mut shaders, SURFACE_MODULE, SURFACE_WESL);
        modules.register(&mut shaders, LIGHT_MODULE, LIGHT_WESL);
        modules.register(&mut shaders, brdf.0, brdf.1);
        for (m, src) in LIBRARY {
            modules.register(&mut shaders, m, *src);
        }
        modules.register(&mut shaders, &module, source.clone());
        // A hand-written module the graph forwards to.
        for (asset, src) in extra {
            shaders.add(Shader::from_wesl(src.to_string(), asset.to_string()));
        }
        let user = shaders.add(Shader::from_wesl(probe(wesl), path.clone()));
        reflect(&shaders, &user, &shader_defs)
            .unwrap_or_else(|e| panic!("{name} with {shader_defs:?}: {e}\n{wesl}"));
        n += 1;
    }
    n
}

/// The graphs that compose on the CPU (the ones that call `light_std` import `bevy_pbr`, which is
/// the GPU tests' to run).
const CPU_GRAPHS: &[&str] = &[
    "wet_stone",
    "wet_plain",
    "toon_chain",
    "ambient_chain",
    "toon_a",
    "toon_b",
    "custom_forward",
];

#[test]
fn every_g3_golden_composes_and_validates_with_naga() {
    let store = g3_store();
    let toon = text(golden_path("toon_light.wesl"));
    for name in CPU_GRAPHS {
        let g = parse(&text(golden_path(&format!("{name}.pgraph")))).unwrap();
        let c = compile(
            &g,
            &library(),
            &CompileOptions {
                path: format!("materials/{name}.pgraph"),
                store: store.clone(),
                ..Default::default()
            },
        );
        assert!(c.ok(), "{name}: {:?}", c.diagnostics);
        assert_eq!(
            c.wesl,
            text(golden_path(&format!("{name}.wesl"))),
            "{name}: the golden is what is validated"
        );
        let n = validate(
            name,
            &g,
            &store,
            &c.wesl,
            &[("materials/toon_light.wesl", toon.as_str())],
        );
        println!("{name}: {n} combinations of defs compose and validate");
    }
}

/// The previews (a node of a light chain with a synthesised `l`, `a` and `s`) are valid shaders.
#[test]
fn the_previews_compose_and_validate_with_naga() {
    let store = g3_store();
    for (name, node) in [
        ("toon_chain", "steps"),
        ("toon_chain", "ndl"),
        ("toon_chain", "base"),
        ("ambient_chain", "blend"),
        ("toon_a", "steps"),
    ] {
        let g = parse(&text(golden_path(&format!("{name}.pgraph")))).unwrap();
        let c = compile(
            &g,
            &library(),
            &CompileOptions {
                path: format!("materials/{name}.pgraph"),
                mode: Mode::PreviewNode(node.to_string()),
                store: store.clone(),
                ..Default::default()
            },
        );
        assert!(c.ok(), "{name}/{node}: {:?}", c.diagnostics);
        let n = validate(name, &g, &store, &c.wesl, &[]);
        println!("preview of {name}/{node}: {n} combinations compose and validate");
    }
    // A light graph on its own.
    let g = parse(&text(golden_path("lights/toon.pgraph"))).unwrap();
    let c = compile(
        &g,
        &library(),
        &CompileOptions {
            path: "materials/lights/toon.pgraph".into(),
            mode: Mode::PreviewNode("steps".into()),
            store: store.clone(),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    // `prism_generated::toon_light` is the light graph's own module (a preview has no material):
    // give it the properties as a surface graph that declares them.
    let mut host = parse(&text(golden_path("toon_a.pgraph"))).unwrap();
    host.name = "toon_light".into();
    let n = validate("toon_light", &host, &store, &c.wesl, &[]);
    println!("preview of the light graph: {n} combinations compose and validate");
}

/// The thumbnails of light and ambient chain nodes (session G7): one `switch` over the tag with
/// the synthesised light of each case, composed and validated by naga with the real light and BRDF
/// modules.
#[test]
fn the_atlas_of_light_chains_composes_and_validates_with_naga() {
    let store = g3_store();
    for (name, nodes) in [
        ("toon_chain", vec!["steps", "ndl", "base", "tint"]),
        ("ambient_chain", vec!["blend"]),
    ] {
        let g = parse(&text(golden_path(&format!("{name}.pgraph")))).unwrap();
        let c = compile(
            &g,
            &library(),
            &CompileOptions {
                path: format!("materials/{name}.pgraph"),
                mode: Mode::Preview(nodes.iter().map(|s| s.to_string()).collect()),
                store: store.clone(),
                ..Default::default()
            },
        );
        assert!(c.ok(), "{name}: {:?}", c.diagnostics);
        assert!(
            c.previews.iter().all(|p| p.ready()),
            "{name}: {:?}",
            c.previews
        );
        let n = validate(name, &g, &store, &c.wesl, &[]);
        println!("atlas of {name}: {n} combinations compose and validate");
    }
    // A light graph on its own: a `surface()` of its own (`default_surface()`) around the cases.
    let g = parse(&text(golden_path("lights/toon.pgraph"))).unwrap();
    let c = compile(
        &g,
        &library(),
        &CompileOptions {
            path: "materials/lights/toon.pgraph".into(),
            mode: Mode::Preview(vec!["steps".into()]),
            store: store.clone(),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.previews.iter().all(|p| p.ready()), "{:?}", c.previews);
    assert!(c.wesl.contains("fn surface(in: SurfaceInput) -> Surface {"));
    let mut host = parse(&text(golden_path("toon_a.pgraph"))).unwrap();
    host.name = "toon_light".into();
    let n = validate("toon_light", &host, &store, &c.wesl, &[]);
    println!("atlas of the light graph: {n} combinations compose and validate");
}

/// A texture sample in a light chain is a sample of mip 0 (the light loop is non-uniform control
/// flow, where `textureSample`'s derivatives are undefined), and naga accepts it.
#[test]
fn a_texture_sample_in_a_light_chain_is_a_level_sample() {
    let g = parse(
        r#"Graph(
    version: 1,
    kind: Surface,
    name: "ramped",
    settings: (model: Graph),
    properties: [Texture(name: "ramp", dim: D2)],
    nodes: [
        (id: "ramp", op: Property("ramp"), at: (0, 0)),
        (id: "n", op: LightInput("N"), at: (0, 0)),
        (id: "l", op: LightInput("L"), at: (0, 0)),
        (id: "ndl", op: Dot, in: (a: From("n"), b: From("l")), at: (0, 0)),
        (id: "uv", op: Combine, in: (x: From("ndl"), y: Const(0.5)), at: (0, 0)),
        (id: "ramped", op: SampleTexture2d, in: (tex: From("ramp"), uv: From("uv")), at: (0, 0)),
        (id: "rgb", op: Swizzle("rgb"), in: (v: From("ramped")), at: (0, 0)),
        (id: "rad", op: LightInput("radiance"), at: (0, 0)),
        (id: "lit", op: Mul, in: (a: From("rgb"), b: From("rad")), at: (0, 0)),
        (id: "lo", op: LightOutput, in: (radiance: From("lit")), at: (0, 0)),
        (id: "out", op: SurfaceOutput, at: (0, 0)),
    ],
)"#,
    )
    .unwrap();
    let store = GraphStore::new();
    let c = compile(
        &g,
        &library(),
        &CompileOptions {
            path: "materials/ramped.pgraph".into(),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(
        c.wesl.contains("textureSampleLevel(ramped::ramp, ramped::ramp_sampler, vec2<f32>(dot(l.N, l.L), 0.5), 0.0)"),
        "{}",
        c.wesl
    );
    assert!(!c.wesl.contains("textureSample("), "{}", c.wesl);
    let n = validate("ramped", &g, &store, &c.wesl, &[]);
    println!("ramped: {n} combinations compose and validate");
}

/// `user_module_path` of `prism_material` and the store's agree on where a light module is.
#[test]
fn the_store_and_the_codegen_agree_on_module_paths() {
    for p in [
        "materials/toon_light.wesl",
        "shaders/lights/painterly.wesl",
        "a/b.pgraph",
    ] {
        assert_eq!(
            prism_nodes::store::module_path(p),
            prism_material::codegen::user_module_path(p),
            "{p}"
        );
    }
}

// ---------------------------------------------------------------------------
// GPU
// ---------------------------------------------------------------------------

fn put(fs: &HotAssets, asset: &str, source: PathBuf) {
    fs.write(asset, &text(source));
}

fn put_g3(fs: &HotAssets) {
    put(
        fs,
        "materials/lib/wet_grade.pgraph",
        golden_path("lib/wet_grade.pgraph"),
    );
    put(
        fs,
        "materials/wet_stone.pgraph",
        golden_path("wet_stone.pgraph"),
    );
    put(
        fs,
        "materials/wet_plain.pgraph",
        golden_path("wet_plain.pgraph"),
    );
}

fn put_examples(fs: &HotAssets) {
    for rel in [
        "materials/graph_toon/toon_model.pgraph",
        "materials/graph_toon/toon_ref.mat.ron",
        "materials/graph_toon/toon_ref.wesl",
        "materials/graph_toon/toon_hand.pgraph",
        "materials/graph_toon/toon_light.wesl",
        "materials/graph_toon/toon_nodes.pgraph",
        "materials/graph_toon/toon_stripes.pgraph",
        "materials/graph_toon/lights/toon.pgraph",
        "materials/graph_lights/painterly.pgraph",
        "materials/graph_lights/rim.pgraph",
        "materials/graph_lights/lit_graph.pgraph",
        "materials/graph_lights/lit_ref.pgraph",
        "materials/graph_lights/lights/painterly.pgraph",
        "materials/graph_lights/lights/rim_standard.pgraph",
        "materials/graph_lights/lights/standard.pgraph",
    ] {
        put(fs, rel, example_path(rel));
    }
}

fn setup(name: &str, prep: impl FnOnce(&HotAssets)) -> Option<(GpuTestContext, HotAssets)> {
    hot(name, prep, |_| {})
}

fn luma(c: [u8; 4]) -> f32 {
    (0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2])) / 255.0
}

/// A sphere with `h`, drawn under the preview scene's lights with the directional light turned to
/// `from` (and the point light off, when `only_sun`).
fn lit_sphere(
    gpu: &mut GpuTestContext,
    h: &Handle<DynamicSurfaceMaterial>,
    from: Option<Vec3>,
    only_sun: bool,
) -> Rgba8Image {
    let h = h.clone();
    gpu.render_preview_with(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |world, anchors| {
            if let Some(from) = from {
                let mut q = world.query::<(&mut Transform, &DirectionalLight)>();
                for (mut t, _) in q.iter_mut(world) {
                    *t = Transform::from_translation(from * 7.0)
                        .looking_at(Vec3::new(0.0, 0.6, 0.0), Vec3::Y);
                }
            }
            if only_sun {
                let mut q = world.query::<(Entity, &PointLight)>();
                let ids: Vec<Entity> = q.iter(world).map(|(e, _)| e).collect();
                for e in ids {
                    world.entity_mut(e).despawn();
                }
            }
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                DynamicMaterial3d(h),
                anchors.transforms[0],
            ));
        },
    )
}

/// The mean luma of the left and the right third of the sphere's pixels (those that are not the
/// background), as `(left, right)`.
fn left_right(img: &Rgba8Image) -> (f32, f32) {
    let (w, h) = (img.width as usize, img.height as usize);
    let at = |x: usize, y: usize| img.pixel(x as u32, y as u32);
    // The sphere sits near the center; take a window around it.
    let (x0, x1, y0, y1) = (w * 3 / 10, w * 7 / 10, h * 3 / 10, h * 7 / 10);
    let (mut l, mut ln, mut r, mut rn) = (0.0, 0, 0.0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            let v = luma(at(x, y));
            let third = (x1 - x0) / 3;
            if x < x0 + third {
                l += v;
                ln += 1;
            } else if x >= x1 - third {
                r += v;
                rn += 1;
            }
        }
    }
    (l / ln as f32, r / rn as f32)
}

/// One subgraph, two materials with different layouts: each material's module has the same
/// function, and editing the subgraph recompiles both.
#[test]
fn one_subgraph_serves_two_materials_and_editing_it_recompiles_both() {
    let Some((mut gpu, fs)) = setup("g3_subgraph", put_g3) else {
        return;
    };
    let stone = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/wet_stone.pgraph");
    let plain = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/wet_plain.pgraph");
    let layout = |gpu: &GpuTestContext, h: &Handle<DynamicSurfaceMaterial>| -> Vec<String> {
        gpu.world()
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(h)
            .unwrap()
            .def()
            .params
            .iter()
            .map(|p| p.name.to_string())
            .collect()
    };
    let (ls, lp) = (layout(&gpu, &stone), layout(&gpu, &plain));
    println!("layouts: wet_stone {ls:?}, wet_plain {lp:?}");
    assert_ne!(ls, lp, "the two materials have different layouts");

    let (s1, a) = dyn_sphere(&mut gpu, &stone);
    let (s2, b) = dyn_sphere(&mut gpu, &plain);
    gpu.assert_images_differ("g3_two_materials", &a, &b);
    gpu.preview_end(s1);
    gpu.preview_end(s2);

    // Both generated modules define the same function, once.
    let seen = |gpu: &GpuTestContext, p: &str| registry(gpu).seen(p).expect(p).wesl.to_string();
    let function = |wesl: &str| -> String {
        let at = wesl.find("fn wet_grade(").expect("the subgraph's function");
        wesl[at..wesl[at..].find("\n}").unwrap() + at + 2].to_string()
    };
    let (ws, wp) = (
        seen(&gpu, "materials/wet_stone.pgraph"),
        seen(&gpu, "materials/wet_plain.pgraph"),
    );
    assert_eq!(function(&ws), function(&wp));
    assert_eq!(ws.matches("fn wet_grade(").count(), 1);
    assert!(ws.contains("mix(0.4, 0.75, moss)"));

    // Edit the subgraph: both users recompile.
    let g0_stone = generations(&mut gpu, "prism_material_wet_stone_");
    let g0_plain = generations(&mut gpu, "prism_material_wet_plain_");
    let loads = (
        registry(&gpu)
            .seen("materials/wet_stone.pgraph")
            .unwrap()
            .shader_loads,
        registry(&gpu)
            .seen("materials/wet_plain.pgraph")
            .unwrap()
            .shader_loads,
    );
    edit(
        &fs,
        "materials/lib/wet_grade.pgraph",
        "b: Const(0.75)",
        "b: Const(0.95)",
    );
    gpu.update_n(60);
    let (ws2, wp2) = (
        seen(&gpu, "materials/wet_stone.pgraph"),
        seen(&gpu, "materials/wet_plain.pgraph"),
    );
    assert!(ws2.contains("mix(0.4, 0.95, moss)"), "{ws2}");
    assert!(wp2.contains("mix(0.4, 0.95, moss)"), "{wp2}");
    let loads2 = (
        registry(&gpu)
            .seen("materials/wet_stone.pgraph")
            .unwrap()
            .shader_loads,
        registry(&gpu)
            .seen("materials/wet_plain.pgraph")
            .unwrap()
            .shader_loads,
    );
    println!(
        "subgraph edit: shader loads +{} (wet_stone), +{} (wet_plain)",
        loads2.0 - loads.0,
        loads2.1 - loads.1
    );
    assert_eq!(loads2.0 - loads.0, 1);
    assert_eq!(loads2.1 - loads.1, 1);
    let g1_stone = generations(&mut gpu, "prism_material_wet_stone_");
    let g1_plain = generations(&mut gpu, "prism_material_wet_plain_");
    println!(
        "subgraph edit: pipelines rebuilt {} of {} (wet_stone), {} of {} (wet_plain)",
        rebuilt(&g0_stone, &g1_stone),
        g0_stone.len(),
        rebuilt(&g0_plain, &g1_plain),
        g0_plain.len()
    );
    assert!(errors(&gpu).is_empty(), "{:?}", errors(&gpu));
    // The pixels follow (a wet, mossy stone: the moss term is in the darkening).
    let (s, after) = dyn_sphere(&mut gpu, &stone);
    gpu.preview_end(s);
    let _ = after;

    // A subgraph that does not compile keeps the last good shader, and the error names the file.
    edit(
        &fs,
        "materials/lib/wet_grade.pgraph",
        "SubInput(\"moss\"), at: (0, 100)",
        "SubInput(\"mossy\"), at: (0, 100)",
    );
    gpu.update_n(30);
    let d = diagnostics(&gpu);
    let errs: Vec<_> = d
        .of("materials/wet_stone.pgraph")
        .iter()
        .filter(|d| d.is_error())
        .collect();
    println!(
        "broken subgraph: {} error(s): {}",
        errs.len(),
        errs.first().map_or(String::new(), |e| e.to_string())
    );
    assert!(!errs.is_empty(), "the users report the subgraph's error");
    assert!(
        errs.iter()
            .any(|e| e.file == "materials/lib/wet_grade.pgraph"),
        "the error names the subgraph's file"
    );
}

// --- The Toon model on the output, and what it must equal ---

fn linear(c: Color) -> LinearRgba {
    LinearRgba::from(c)
}

fn render_row(gpu: &mut GpuTestContext, base: &Handle<DynamicSurfaceMaterial>) -> Rgba8Image {
    let base = base.clone();
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        move |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let mut d = world
                    .resource::<Assets<DynamicSurfaceMaterial>>()
                    .get(&base)
                    .unwrap()
                    .clone();
                d.set("base_color", linear(m.base_color)).unwrap();
                d.set("metallic", m.metallic).unwrap();
                d.set("roughness", m.perceptual_roughness).unwrap();
                let h = world
                    .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                    .add(d);
                world.spawn((Mesh3d(anchors.sphere.clone()), DynamicMaterial3d(h), *t));
            }
        },
    )
}

fn typed_golden(gpu: &GpuTestContext, name: &str) -> Option<Rgba8Image> {
    let dir = golden_dir(gpu.adapter_name());
    let path = dir
        .join("../../../../prism_material/tests/golden")
        .join(dir.file_name().unwrap())
        .join(format!("{name}.png"));
    path.exists().then(|| Rgba8Image::load_png(&path).unwrap())
}

fn record(label: &str, a: &Rgba8Image, b: &Rgba8Image) {
    let d = ImageDiff::compute(a, b);
    println!(
        "G3 {label}: max {}/255, mean {:.4}, {} of {} pixels differ",
        d.max,
        d.mean,
        d.over(0),
        d.total
    );
}

/// `Toon` chosen on the output with `toon_params` packing `Surface.custom` draws the golden of the
/// hand-written `model: Toon` material (and of the typed derive), 0/255.
#[test]
fn toon_chosen_on_the_output_is_the_goldens_toon() {
    let Some((mut gpu, _fs)) = setup("g3_toon_model", put_examples) else {
        return;
    };
    let graph = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_toon/toon_model.pgraph");
    let twin = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_toon/toon_ref.mat.ron");
    let a = render_row(&mut gpu, &graph);
    let b = render_row(&mut gpu, &twin);
    record(
        "toon model on the output vs the hand-written .mat.ron",
        &a,
        &b,
    );
    gpu.assert_images_match("g3_toon_model_vs_twin", &b, &a, Tolerance::Exact);
    match typed_golden(&gpu, "shading_toon") {
        Some(typed) => {
            record(
                "toon model on the output vs the typed shading_toon golden",
                &typed,
                &a,
            );
            gpu.assert_images_match("g3_toon_model_vs_typed", &typed, &a, Tolerance::Exact);
        }
        None => println!("SKIP the typed golden of shading_toon (not for this adapter)"),
    }
    // The model really is on: `Lit` draws something else.
    let lit = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_lights/lit_ref.pgraph");
    let lit_img = {
        let h = lit.clone();
        gpu.render_preview_with(
            PreviewScene::SpheresRow,
            &PreviewSettings::default(),
            move |world, anchors| {
                for (t, m) in
                    anchors
                        .transforms
                        .iter()
                        .zip(row_materials(AlphaMode::Opaque, 1.0, None))
                {
                    let mut d = world
                        .resource::<Assets<DynamicSurfaceMaterial>>()
                        .get(&h)
                        .unwrap()
                        .clone();
                    d.set("tint", linear(m.base_color)).unwrap();
                    d.set("roughness", m.perceptual_roughness).unwrap();
                    let h = world
                        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                        .add(d);
                    world.spawn((Mesh3d(anchors.sphere.clone()), DynamicMaterial3d(h), *t));
                }
            },
        )
    };
    gpu.assert_images_differ("g3_toon_vs_lit", &lit_img, &a);
}

/// The same toon light, hand-written (`model: Custom` forwarding to `toon_light.wesl`) and authored
/// as nodes (a `kind: Light` graph), draws the same pixels, 0/255.
#[test]
fn the_toon_light_as_nodes_equals_the_hand_written_light() {
    let Some((mut gpu, _fs)) = setup("g3_toon_light", put_examples) else {
        return;
    };
    let hand = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_toon/toon_hand.pgraph");
    let nodes = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_toon/toon_nodes.pgraph");
    let stripes =
        load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_toon/toon_stripes.pgraph");
    // The layouts: the light graph's properties joined the material's.
    let names = |gpu: &GpuTestContext, h: &Handle<DynamicSurfaceMaterial>| -> Vec<String> {
        gpu.world()
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(h)
            .unwrap()
            .def()
            .params
            .iter()
            .map(|p| p.name.to_string())
            .collect()
    };
    println!(
        "toon_nodes layout {:?}, toon_stripes layout {:?}",
        names(&gpu, &nodes),
        names(&gpu, &stripes)
    );
    assert_eq!(names(&gpu, &nodes), ["tint", "bands", "softness"]);
    assert_eq!(
        names(&gpu, &stripes),
        ["stripes", "tint", "bands", "softness"]
    );

    for sun in [
        None,
        Some(Vec3::new(-0.6, 0.8, 0.5)),
        Some(Vec3::new(0.7, 0.3, 0.6)),
    ] {
        let a = lit_sphere(&mut gpu, &hand, sun, false);
        let b = lit_sphere(&mut gpu, &nodes, sun, false);
        record(
            &format!("toon light: hand-written vs nodes, sun {sun:?}"),
            &a,
            &b,
        );
        gpu.assert_images_match("g3_toon_hand_vs_nodes", &a, &b, Tolerance::Exact);
    }
    // The second user of the light graph draws, banded, and differently from the first.
    let c = lit_sphere(&mut gpu, &stripes, None, false);
    let b = lit_sphere(&mut gpu, &nodes, None, false);
    gpu.assert_images_differ("g3_toon_stripes", &b, &c);

    // Turning the sun changes the bands: the brightest band moves to the side the sun is on.
    let from_left = lit_sphere(&mut gpu, &nodes, Some(Vec3::new(-0.9, 0.5, 0.4)), true);
    let from_right = lit_sphere(&mut gpu, &nodes, Some(Vec3::new(0.9, 0.5, 0.4)), true);
    let (ll, lr) = left_right(&from_left);
    let (rl, rr) = left_right(&from_right);
    println!(
        "toon bands, sun from the left: left {ll:.3} right {lr:.3}; from the right: left {rl:.3} right {rr:.3}"
    );
    assert!(
        ll > lr + 0.02 && rr > rl + 0.02,
        "the bright side follows the sun"
    );
    gpu.assert_images_differ("g3_toon_sun", &from_left, &from_right);
}

/// The plain `StandardLight` graph is `Lit`, 0/255.
#[test]
fn the_standard_light_graph_is_lit() {
    let Some((mut gpu, _fs)) = setup("g3_standard", put_examples) else {
        return;
    };
    let graph = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_lights/lit_graph.pgraph");
    let lit = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_lights/lit_ref.pgraph");
    for sun in [None, Some(Vec3::new(-0.6, 0.8, 0.5))] {
        let a = lit_sphere(&mut gpu, &lit, sun, false);
        let b = lit_sphere(&mut gpu, &graph, sun, false);
        record(&format!("StandardLight graph vs Lit, sun {sun:?}"), &a, &b);
        gpu.assert_images_match("g3_standard_vs_lit", &a, &b, Tolerance::Exact);
    }
    let row_a = render_row_tint(&mut gpu, &lit);
    let row_b = render_row_tint(&mut gpu, &graph);
    record("StandardLight graph vs Lit, SpheresRow", &row_a, &row_b);
    gpu.assert_images_match("g3_standard_vs_lit_row", &row_a, &row_b, Tolerance::Exact);
}

fn render_row_tint(gpu: &mut GpuTestContext, base: &Handle<DynamicSurfaceMaterial>) -> Rgba8Image {
    let base = base.clone();
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        move |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let mut d = world
                    .resource::<Assets<DynamicSurfaceMaterial>>()
                    .get(&base)
                    .unwrap()
                    .clone();
                d.set("tint", linear(m.base_color)).unwrap();
                d.set("roughness", m.perceptual_roughness).unwrap();
                let h = world
                    .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                    .add(d);
                world.spawn((Mesh3d(anchors.sphere.clone()), DynamicMaterial3d(h), *t));
            }
        },
    )
}

/// A painterly light and a rim-plus-standard light, authored as nodes: each sphere is lit on the
/// side the sun is on, and the two look different from `Lit`.
#[test]
fn the_painterly_and_the_rim_lights_respond_to_the_light_direction() {
    let Some((mut gpu, _fs)) = setup("g3_lights", put_examples) else {
        return;
    };
    let lit = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/graph_lights/lit_ref.pgraph");
    for name in ["painterly", "rim"] {
        let h = load::<DynamicSurfaceMaterial>(
            &mut gpu,
            &format!("materials/graph_lights/{name}.pgraph"),
        );
        let from_left = lit_sphere(&mut gpu, &h, Some(Vec3::new(-0.9, 0.5, 0.4)), true);
        let from_right = lit_sphere(&mut gpu, &h, Some(Vec3::new(0.9, 0.5, 0.4)), true);
        let (ll, lr) = left_right(&from_left);
        let (rl, rr) = left_right(&from_right);
        println!(
            "{name}: sun from the left: left {ll:.3} right {lr:.3}; from the right: left {rl:.3} right {rr:.3}"
        );
        assert!(
            ll > lr + 0.01,
            "{name}: lit on the left when the sun is on the left"
        );
        assert!(
            rr > rl + 0.01,
            "{name}: lit on the right when the sun is on the right"
        );
        gpu.assert_images_differ(&format!("g3_{name}_sun"), &from_left, &from_right);
        // Not `Lit`'s look under the same light.
        let l = lit_sphere(&mut gpu, &lit, Some(Vec3::new(-0.9, 0.5, 0.4)), true);
        gpu.assert_images_differ(&format!("g3_{name}_vs_lit"), &l, &from_left);
    }
}
