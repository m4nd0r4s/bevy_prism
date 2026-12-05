//! The loaders of the shader graph (prism-c9z.23, c9z.27): one loader per asset type whatever
//! the order of the plugins, `graph:` in `.mat.ron` with errors that name the file and line,
//! `file_dependencies` of a graph that calls user code, a hosted graph refused as a material, and
//! the diagnostics raised as `ShaderError`.
//!
//!   cargo test -p prism_asset --features graph --test graph_load -- --nocapture --test-threads=1

mod graph_common;

use bevy::asset::LoadState;
use bevy::prelude::*;
use graph_common::*;
use prism_asset::prelude::*;
use prism_asset::{GraphDiagnostics, PgraphPlugin};
use prism_material::prelude::*;
use prism_nodes::{CallIn, CallOut, CallSig, NodeLibrary, StageReq, Ty};
use prism_test::{GpuTestConfig, GpuTestContext};

/// A typed host whose shader is a graph (the registration loads it at once).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/stone.pgraph")]
struct Stone {
    #[param]
    tint: LinearRgba,
    #[param]
    gain: f32,
}

fn context(name: &str) -> Option<GpuTestContext> {
    let gpu = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    });
    let mut gpu = gpu;
    match &mut gpu {
        Some(g) => install_probes(g.app()),
        None => println!("SKIP {name} (no GPU adapter)"),
    }
    gpu
}

/// What the loaders warn about when two of them could take a file.
fn ambiguity_warnings(gpu: &GpuTestContext) -> Vec<String> {
    gpu.logs()
        .into_iter()
        .map(|l| format!("{l:?}"))
        .filter(|l| l.contains("Multiple") || l.contains("multiple") || l.contains("ambiguous"))
        .collect()
}

fn loads(gpu: &mut GpuTestContext) {
    // A `.mat.ron` instance, a `.pgraph` as a material, and the same file as a shader.
    let m = load::<DynamicSurfaceMaterial>(gpu, "materials/moss_stone_mat.mat.ron");
    let g = load::<DynamicSurfaceMaterial>(gpu, "materials/moss_stone.pgraph");
    let plain = load::<DynamicSurfaceMaterial>(gpu, "materials/lava.mat.ron");
    let shader: Handle<Shader> = load(gpu, "materials/moss_stone.pgraph");
    let a = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
    assert!(a.get(&m).is_some() && a.get(&g).is_some() && a.get(&plain).is_some());
    assert!(
        gpu.world()
            .resource::<Assets<Shader>>()
            .get(&shader)
            .is_some()
    );
    let moss = a.get(&m).unwrap();
    assert_eq!(moss.def().name, "moss_stone");
    assert_eq!(
        moss.def()
            .params
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["tint", "moss_tint", "scale", "moss_amount"],
        "the layout is the graph's, in declaration order"
    );
    assert_eq!(moss.get("moss_amount"), Some(MatValue::F32(0.6)));
    assert!(matches!(
        moss.get("albedo"),
        Some(MatValue::Texture(Some(_)))
    ));
    assert_eq!(moss.get("triplanar"), Some(MatValue::Bool(true)));
    assert_eq!(
        moss.def().ui,
        vec![
            ("scale".into(), (f64::from(0.05f32), 4.0)),
            ("moss_amount".into(), (0.0, 1.0))
        ]
    );
    // The `.pgraph` has no `.mat.ron` to give it a texture.
    assert!(matches!(
        a.get(&g).unwrap().get("albedo"),
        Some(MatValue::Texture(None))
    ));
}

/// Plugin order does not decide which loader runs: `.mat.ron` and `.pgraph` load as materials and
/// as a shader whether `PgraphPlugin` came before the material plugin or the material plugin
/// brought it (a duplicate is the plugin's own error).
#[test]
fn plugin_order_does_not_matter() {
    for explicit_first in [true, false] {
        let Some(mut gpu) = context("plugin_order") else {
            return;
        };
        if explicit_first {
            gpu.app().add_plugins(PgraphPlugin::default());
        }
        gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
        loads(&mut gpu);
        let w = ambiguity_warnings(&gpu);
        assert!(w.is_empty(), "explicit_first={explicit_first}: {w:?}");
        println!("plugin order explicit_first={explicit_first}: ok");
    }
}

/// A typed material registered first loads its graph shader: `add_surface_material_asset` brings
/// the loader itself.
#[test]
fn a_typed_material_registration_brings_the_loader() {
    let Some(mut gpu) = context("typed_registration") else {
        return;
    };
    gpu.app().add_surface_material_asset::<Stone>();
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    loads(&mut gpu);
    let shader: Handle<Shader> = load(&mut gpu, "materials/stone.pgraph");
    assert!(
        gpu.world()
            .resource::<Assets<Shader>>()
            .get(&shader)
            .is_some()
    );
    assert!(ambiguity_warnings(&gpu).is_empty());
}

/// A graph with a host is a typed material's shader: asked for as a material it is an error that
/// says so, and nothing is replaced.
#[test]
fn a_hosted_graph_is_refused_as_a_material() {
    let Some(mut gpu) = context("hosted_refused") else {
        return;
    };
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    let h: Handle<DynamicSurfaceMaterial> = gpu
        .world()
        .resource::<AssetServer>()
        .load("materials/stone.pgraph");
    let id = h.id().untyped();
    gpu.update_until("the load to fail", 600, |w| {
        matches!(
            w.resource::<AssetServer>().load_state(id),
            LoadState::Failed(_)
        )
    });
    let LoadState::Failed(e) = gpu.world().resource::<AssetServer>().load_state(id) else {
        unreachable!()
    };
    println!("{e}");
    let e = e.to_string();
    assert!(
        e.contains("host: \"stone\"") && e.contains("shader ="),
        "{e}"
    );
}

/// What a `.mat.ron` that instantiates a graph can get wrong, each with the file and the line.
#[test]
fn graph_instances_report_what_they_get_wrong() {
    let Some(mut gpu) = context("instance_errors") else {
        return;
    };
    let fs = gpu.hot_assets().unwrap().clone();
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    let cases: &[(&str, &str, &str, usize)] = &[
        (
            "e_param.mat.ron",
            "(\n    graph: \"materials/moss_stone.pgraph\",\n    params: ( moss_amout: 1.0 ),\n)",
            "did you mean `moss_amount`",
            3,
        ),
        (
            "e_texture.mat.ron",
            "(\n    graph: \"materials/moss_stone.pgraph\",\n    textures: ( albedoo: \"textures/moss.png\" ),\n)",
            "did you mean `albedo`",
            3,
        ),
        (
            "e_variant.mat.ron",
            "(\n    graph: \"materials/moss_stone.pgraph\",\n    variants: ( triplaner: false ),\n)",
            "did you mean `triplanar`",
            3,
        ),
        (
            "e_shader.mat.ron",
            "(\n    graph: \"materials/moss_stone.pgraph\",\n    shader: \"materials/rock.wesl\",\n)",
            "cannot be combined with `graph:`",
            3,
        ),
        (
            "e_type.mat.ron",
            "(\n    graph: \"materials/moss_stone.pgraph\",\n    params: ( moss_amount: (1.0, 2.0) ),\n)",
            "the graph declared f32",
            3,
        ),
        (
            "e_syntax.mat.ron",
            "(\n    graph: \"materials/e_bad.pgraph\",\n)",
            "unknown op `Mull`",
            6,
        ),
    ];
    fs.write(
        "materials/e_bad.pgraph",
        "Graph(\n    version: 1,\n    kind: Surface,\n    name: \"e_bad\",\n    nodes: [\n        (id: \"a\", op: Mull),\n    ],\n)\n",
    );
    for (file, text, expect, line) in cases {
        let path = format!("materials/{file}");
        fs.write(&path, text);
        let h: Handle<DynamicSurfaceMaterial> =
            gpu.world().resource::<AssetServer>().load(path.clone());
        let id = h.id().untyped();
        gpu.update_until(&format!("{file} to fail"), 600, |w| {
            matches!(
                w.resource::<AssetServer>().load_state(id),
                LoadState::Failed(_)
            )
        });
        let LoadState::Failed(e) = gpu.world().resource::<AssetServer>().load_state(id) else {
            unreachable!()
        };
        let e = e.to_string();
        println!("{file}: {e}");
        assert!(e.contains(expect), "{file}: {e}");
        let want_file = if *file == "e_syntax.mat.ron" {
            "e_bad.pgraph"
        } else {
            file
        };
        assert!(e.contains(&format!("{want_file}:{line}:")), "{file}: {e}");
    }
    // The syntax error is also a diagnostic of the graph, raised as a `ShaderError`.
    gpu.update_n(3);
    let d = diagnostics(&gpu);
    assert!(
        d.of("materials/e_bad.pgraph")
            .iter()
            .any(|x| x.message.contains("unknown op")),
        "{d:?}"
    );
    assert!(
        errors(&gpu)
            .iter()
            .any(|x| x.file.as_deref() == Some("materials/e_bad.pgraph") && x.line == Some(6))
    );
}

/// A graph that calls user code imports the module, loads it as a dependency, and reloads when
/// the module is edited (the scan of `bevy_shader`'s `ShaderLoader`).
#[test]
fn a_graph_depends_on_the_user_modules_it_imports() {
    let Some(mut gpu) = context("file_dependencies") else {
        return;
    };
    let mut library = NodeLibrary::builtin();
    library.insert(CallSig {
        path: "package::materials::shade_lib::shade".into(),
        inputs: vec![CallIn {
            name: "x".into(),
            ty: Ty::F32,
            default: None,
        }],
        outputs: vec![CallOut {
            name: "out".into(),
            ty: Ty::F32,
            member: None,
        }],
        stage: StageReq::Any,
        requires: Vec::new(),
    });
    gpu.app().add_plugins(PgraphPlugin::with_library(library));
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    let fs = gpu.hot_assets().unwrap().clone();
    let h: Handle<Shader> = load(&mut gpu, "materials/uses_lib.pgraph");
    let shader = gpu
        .world()
        .resource::<Assets<Shader>>()
        .get(&h)
        .unwrap()
        .clone();
    assert!(
        shader
            .source
            .as_str()
            .contains("import package::materials::shade_lib::shade;")
    );
    assert_eq!(
        shader.file_dependencies.len(),
        1,
        "the user module is a dependency"
    );
    assert_eq!(
        shader.file_dependencies[0]
            .path()
            .map(|p| p.to_string())
            .as_deref(),
        Some("materials/shade_lib.wesl")
    );
    let before = registry(&gpu)
        .seen("materials/uses_lib.pgraph")
        .unwrap()
        .shader_loads;
    // Edit the module: the graph reloads (a loader dependency).
    let lib = fs.read("materials/shade_lib.wesl").unwrap();
    fs.modify("materials/shade_lib.wesl", &lib.replace("0.25", "0.75"));
    gpu.update_until("the graph to reload", 600, |w| {
        w.resource::<prism_asset::GraphRegistry>()
            .seen("materials/uses_lib.pgraph")
            .unwrap()
            .shader_loads
            > before
    });
}

/// A graph with a compile error as a material that is not loaded yet: the loader of the shader
/// fails, the diagnostic names the node and the line, and it is a `ShaderError`.
#[test]
fn compile_errors_are_raised_as_shader_errors() {
    let Some(mut gpu) = context("raised") else {
        return;
    };
    let fs = gpu.hot_assets().unwrap().clone();
    fs.write(
        "materials/e_type.pgraph",
        "Graph(\n    version: 1,\n    kind: Surface,\n    name: \"e_type\",\n    properties: [Param(name: \"tint\", ty: Color, default: Rgba(1.0, 1.0, 1.0, 1.0))],\n    nodes: [\n        (id: \"tint\", op: Property(\"tint\")),\n        (id: \"out\", op: SurfaceOutput, in: (roughness: From(\"tint\"))),\n    ],\n)\n",
    );
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    let h: Handle<Shader> = gpu
        .world()
        .resource::<AssetServer>()
        .load("materials/e_type.pgraph");
    let id = h.id().untyped();
    gpu.update_until("the shader to fail", 600, |w| {
        matches!(
            w.resource::<AssetServer>().load_state(id),
            LoadState::Failed(_)
        )
    });
    gpu.update_n(3);
    let errs = errors(&gpu);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    println!("{}", errs[0]);
    assert_eq!(errs[0].code.as_deref(), Some("graph::type"));
    assert_eq!(errs[0].file.as_deref(), Some("materials/e_type.pgraph"));
    assert_eq!(errs[0].line, Some(8));
    assert!(
        errs[0]
            .label
            .as_deref()
            .unwrap()
            .contains("node `out`, port `roughness`")
    );
    assert!(errs[0].help.iter().any(|h| h.contains("Swizzle")));
    let d: GraphDiagnostics = diagnostics(&gpu);
    assert_eq!(d.on_node("materials/e_type.pgraph", "out").count(), 1);
    assert!(!d.is_clean());
}

/// Save-back writes values into a `.mat.ron`; a graph material is saved by editing the graph.
#[test]
fn save_back_refuses_a_graph_file() {
    let Some(mut gpu) = context("save_refused") else {
        return;
    };
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/moss_stone.pgraph");
    let e = prism_asset::save_material(gpu.world_mut(), h.id().untyped()).unwrap_err();
    assert!(e.to_string().contains("shader graph"), "{e}");
}
