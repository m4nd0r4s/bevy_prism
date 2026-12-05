//! The shader graph's compile goldens composed and validated by naga on the CPU, no GPU
//! (proposal §4.5): every golden graph of `prism_nodes`, with every combination of its variants
//! and `HAS_*` defs, against the real `surface@1` contract, the real library and the generated
//! module of the dynamic material the graph defines. Also: the tables of `prism_nodes` against
//! the WESL they describe (the contract's structs, the library's signatures).
//!
//!   cargo test -p prism_asset --features graph --test graph_compile

use std::path::PathBuf;

use bevy::prelude::*;
use prism_asset::chain::ChainFile;
use prism_asset::dynamic::{GraphSeed, build_dynamic_with_graph};
use prism_material::codegen::varyings::reflect_user_module;
use prism_material::{SURFACE_MODULE, SURFACE_WESL};
use prism_nodes::contract;
use prism_nodes::{
    CompileOptions, Graph, Lit, Node, NodeLibrary, Op, Property, StageReq, Ty, Wire, compile, parse,
};
use prism_shader::library::LIBRARY;
use prism_shader::{GeneratedModules, ShaderDefVal, reflect};

fn golden(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../prism_nodes/tests/golden")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const GRAPHS: &[&str] = &["moss_stone", "wave", "rock_switches", "misc", "basic_set"];

/// The dynamic material the graph defines: its generated module and its variants and textures.
fn material_of(g: &Graph, path: &str) -> prism_asset::DynamicSurfaceMaterial {
    let seed = GraphSeed::from_graph(g, path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let chain = [ChainFile {
        path: path.to_string().into(),
        src: format!("( graph: {path:?} )"),
    }];
    build_dynamic_with_graph(&chain, &mut |_| Handle::default(), &seed).unwrap()
}

/// The probe: a fragment entry that calls the hooks (a user module has no entry point, and
/// composition keeps only what an entry point reaches).
fn probe(g: &Graph, wesl: &str) -> String {
    let hooks = reflect_user_module(wesl).unwrap_or_else(|e| panic!("{e}\n{wesl}"));
    let mut text = wesl.to_string();
    text.push_str(
        "\n@group(0) @binding(0) var<storage, read_write> probe_out: array<vec4<f32>>;\n",
    );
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
        text.push_str("    probe_out[0] = vec4<f32>(vo.world_position + vo.world_normal, vo.uv.x + vo.color.x);\n");
    } else {
        text.push_str("    let s = surface(si);\n");
    }
    text.push_str("    return vec4<f32>(s.base_color, s.alpha) + s.custom + vec4<f32>(s.emissive + s.normal, s.roughness + s.metallic + s.occlusion);\n}\n");
    let _ = g;
    text
}

/// The `MaterialGlobals` a graph of the goldens reads (`globals(..)` of the dynamic material).
#[derive(prism_gpu::globals::MaterialGlobals, Resource, Default, Clone)]
#[globals(name = "dd_wind")]
struct DdWind {
    strength: f32,
    gain: f32,
}

/// Composes and validates `wesl` for every combination of the shader defs a graph can have: each
/// bool variant and `HAS_*` on and off, and each value of an enum variant (its index and the one
/// flag that is true, as a `GpuType` enum's `ShaderDefSource` writes them).
fn validate(name: &str, g: &Graph, wesl: &str) -> usize {
    use prism_asset::MatType;
    use prism_gpu::globals::{globals_module_source, globals_shader_defs_named};
    let path = format!("materials/{name}.pgraph");
    let m = material_of(g, &path);
    let def = m.def();
    let (module, source) = def.generated_module();
    let mut defs: Vec<String> = def
        .variants
        .iter()
        .filter(|v| !matches!(v.ty, MatType::Enum(_)))
        .map(|v| v.name.to_ascii_uppercase())
        .chain(
            def.textures
                .iter()
                .filter(|t| t.storage.is_none())
                .map(|t| format!("HAS_{}", t.name.to_ascii_uppercase())),
        )
        .collect();
    defs.sort();
    let enums: Vec<(String, &'static [(&'static str, u32)])> = def
        .variants
        .iter()
        .filter_map(|v| match &v.ty {
            MatType::Enum(vs) => Some((v.name.to_ascii_uppercase(), *vs)),
            _ => None,
        })
        .collect();
    let combos: usize = enums.iter().map(|(_, vs)| vs.len()).product();
    let mut n = 0;
    for mask in 0u32..(1 << defs.len()) {
        for combo in 0..combos {
            // `constants::MATERIAL_BIND_GROUP` is a global def of Bevy's pipeline cache.
            let mut shader_defs: Vec<ShaderDefVal> = vec![ShaderDefVal::UInt(
                "MATERIAL_BIND_GROUP".into(),
                prism_material::MATERIAL_BIND_GROUP,
            )];
            shader_defs.extend(
                defs.iter()
                    .enumerate()
                    .map(|(i, d)| ShaderDefVal::Bool(d.clone().into(), mask & (1 << i) != 0)),
            );
            let mut rest = combo;
            for (enum_name, vs) in &enums {
                let value = vs[rest % vs.len()].1;
                rest /= vs.len();
                shader_defs.push(ShaderDefVal::UInt(enum_name.clone().into(), value));
                for (variant, v) in vs.iter() {
                    shader_defs.push(ShaderDefVal::Bool(
                        format!("{enum_name}_{}", prism_shader::shader_def_name(variant)).into(),
                        *v == value,
                    ));
                }
            }
            for (i, g) in def.globals.iter().enumerate() {
                shader_defs.extend(globals_shader_defs_named(
                    g,
                    prism_material::MATERIAL_BIND_GROUP,
                    110 + i as u32,
                ));
            }
            let mut shaders = Assets::<Shader>::default();
            let mut modules = GeneratedModules::default();
            modules.register(&mut shaders, SURFACE_MODULE, SURFACE_WESL);
            for (m, src) in LIBRARY {
                modules.register(&mut shaders, m, *src);
            }
            modules.register(
                &mut shaders,
                "bevy_prism::globals::dd_wind",
                globals_module_source::<DdWind>(),
            );
            modules.register(&mut shaders, &module, source.clone());
            let user = shaders.add(Shader::from_wesl(probe(g, wesl), path.clone()));
            reflect(&shaders, &user, &shader_defs)
                .unwrap_or_else(|e| panic!("{name} with {shader_defs:?}: {e}\n{wesl}"));
            n += 1;
        }
    }
    n
}

#[test]
fn every_golden_composes_and_validates_with_naga() {
    for name in GRAPHS {
        let g = parse(&golden(&format!("{name}.pgraph"))).unwrap();
        let c = compile(
            &g,
            &library(),
            &CompileOptions {
                path: format!("materials/{name}.pgraph"),
                ..Default::default()
            },
        );
        assert!(c.ok(), "{name}: {:?}", c.diagnostics);
        // The golden file is what is validated.
        assert_eq!(c.wesl, golden(&format!("{name}.wesl")), "{name}");
        let n = validate(name, &g, &c.wesl);
        println!("{name}: {n} combinations of defs compose and validate");
    }
}

/// The thumbnails (session G7): the atlas of a texture chain, one `switch` over `in.tag` whose
/// cases sample textures and call library functions, composes and validates with naga. A switch
/// on the tag is non-uniform control flow, so what naga accepts there decides what a thumbnail
/// may call (a sample takes a level; derivatives are left out).
#[test]
fn the_atlas_composes_and_validates_with_naga() {
    let g = parse(&golden("g7/texture_chain.pgraph")).unwrap();
    let ids: Vec<String> = [
        "uv", "tiling", "sample", "blend", "lum", "post", "ncomb", "normal", "bump", "wet",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let c = compile(
        &g,
        &library(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            mode: prism_nodes::Mode::Preview(ids),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert!(c.previews.iter().all(|p| p.ready()), "{:?}", c.previews);
    let n = validate("texture_chain", &g, &c.wesl);
    println!("atlas of texture_chain: {n} combinations of defs compose and validate");
    // The single node preview of the sphere is a plain module too.
    let one = compile(
        &g,
        &library(),
        &CompileOptions {
            path: "materials/texture_chain.pgraph".into(),
            mode: prism_nodes::Mode::PreviewNode("normal".into()),
            ..Default::default()
        },
    );
    assert!(one.ok(), "{:?}", one.diagnostics);
    validate("texture_chain", &g, &one.wesl);
}

/// The data of a graph-owned material (session G4): instances, a global, cube, 3D and array
/// textures and an enum switch compose and validate under every value of the enum.
#[test]
fn the_data_golden_composes_and_validates_with_naga() {
    let g = parse(&golden("g4/graph_data.pgraph")).unwrap();
    let c = compile(
        &g,
        &library(),
        &CompileOptions {
            path: "materials/graph_data.pgraph".into(),
            ..Default::default()
        },
    );
    assert!(c.ok(), "{:?}", c.diagnostics);
    assert_eq!(c.wesl, golden("g4/graph_data.wesl"));
    let n = validate("graph_data", &g, &c.wesl);
    // Three values of `quality` times the `HAS_*` of three textures.
    assert_eq!(n, 3 * 8);
    println!("graph_data: {n} combinations of defs compose and validate");
}

/// The compiler's `Surface`, `SurfaceInput`, `VertexInput` and `VertexOut` tables are the
/// contract's structs.
#[test]
fn the_contract_tables_are_surface_wesl() {
    fn fields(src: &str, name: &str) -> Vec<(String, String)> {
        let start = src
            .find(&format!("struct {name} {{"))
            .unwrap_or_else(|| panic!("struct {name}"));
        let body = &src[start..];
        let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
        body.lines()
            .map(|l| l.split("//").next().unwrap().trim())
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (n, t) = l.trim_end_matches(',').split_once(':').unwrap();
                (n.trim().to_string(), t.trim().replace(' ', ""))
            })
            .collect()
    }
    let table = |t: &[(&str, Ty)]| -> Vec<(String, String)> {
        t.iter().map(|(n, ty)| (n.to_string(), ty.wgsl())).collect()
    };
    assert_eq!(
        fields(SURFACE_WESL, "SurfaceInput"),
        table(contract::SURFACE_INPUT)
    );
    assert_eq!(
        fields(SURFACE_WESL, "VertexInput"),
        table(contract::VERTEX_INPUT)
    );
    assert_eq!(
        fields(SURFACE_WESL, "VertexOut"),
        table(contract::VERTEX_OUTPUT)
    );
    // `normal_space` is a setting, not a port.
    let mut surface = fields(SURFACE_WESL, "Surface");
    let at = surface
        .iter()
        .position(|(n, _)| n == "normal_space")
        .unwrap();
    assert_eq!(surface.remove(at).1, "u32");
    assert_eq!(surface, table(contract::SURFACE_OUTPUT));
    for d in contract::STABLE_DEFS {
        let doc = include_str!("../../../docs/surface-contract.md");
        assert!(doc.contains(d), "{d} is not a stable def of the contract");
    }
}

/// The library the tests compile against: the built-in modules, scanned (what the plugin holds).
fn library() -> NodeLibrary {
    (*prism_asset::NodeLibrary::with_builtin().snapshot()).clone()
}

/// A constant of type `ty` (a node of the graph under test when the type has no literal).
fn constant(g: &mut Graph, owner: &str, port: &str, ty: Ty) -> Wire {
    let c = |l: Lit| Wire::Const(l);
    match ty {
        Ty::Scalar(prism_nodes::Scalar::F32) => c(Lit::F32(0.5)),
        Ty::Scalar(prism_nodes::Scalar::I32) => c(Lit::I32(2)),
        Ty::Scalar(prism_nodes::Scalar::U32) => c(Lit::U32(2)),
        Ty::Scalar(prism_nodes::Scalar::Bool) => c(Lit::Bool(true)),
        Ty::Vec(n, prism_nodes::Scalar::F32) => c(Lit::Vec(vec![0.5; n as usize])),
        Ty::Vec(n, prism_nodes::Scalar::I32) => c(Lit::IVec(vec![2; n as usize])),
        Ty::Vec(n, prism_nodes::Scalar::U32) => c(Lit::UVec(vec![2; n as usize])),
        Ty::Vec(n, prism_nodes::Scalar::Bool) => c(Lit::BVec(vec![true; n as usize])),
        Ty::Mat(n) => {
            let id = format!("{owner}_{port}");
            let mut m = Node::new(&id, Op::MakeMatrix);
            for k in 0..n {
                let mut col = vec![0.0; n as usize];
                col[k as usize] = 1.0;
                m = m.with(&format!("c{k}"), Wire::Const(Lit::Vec(col)));
            }
            g.nodes.push(m);
            Wire::from(&id)
        }
        Ty::Texture(_) => {
            let id = format!("{owner}_{port}");
            g.nodes.push(Node::new(&id, Op::Property("tex".into())));
            Wire::from(&id)
        }
        Ty::Color => c(Lit::Rgba([0.5; 4])),
    }
}

/// A graph with one node that calls library function `sig`, with every port that has no default
/// given a constant, and every output folded into the roughness (so nothing is dead).
fn graph_of_node(sig: &prism_nodes::CallSig) -> Graph {
    let mut g = Graph::new("probe", prism_nodes::Kind::Surface);
    g.properties.push(Property::Texture {
        name: "tex".into(),
        dim: prism_nodes::Dim::D2,
        optional: false,
        src: Default::default(),
    });
    let mut call = Node::new("call", Op::Call(sig.path.clone()));
    for i in &sig.inputs {
        if i.default.is_none() {
            let w = constant(&mut g, "call", &i.name, i.ty);
            call = call.with(&i.name, w);
        }
    }
    g.nodes.push(call);
    // Each output to an `f32`: a scalar as is, a vector by `dot(v, v)`, an integer cast first, a
    // bool selected, a matrix by its determinant.
    let mut terms: Vec<Wire> = Vec::new();
    for (k, o) in sig.outputs.iter().enumerate() {
        let src = if sig.outputs.len() == 1 {
            Wire::from("call")
        } else {
            Wire::port("call", &o.name)
        };
        let id = |s: &str| format!("o{k}_{s}");
        let float = match o.ty {
            Ty::Scalar(prism_nodes::Scalar::F32) => src,
            Ty::Scalar(prism_nodes::Scalar::Bool) => {
                g.nodes.push(
                    Node::new(&id("sel"), Op::Select)
                        .with("f", Wire::Const(Lit::F32(0.0)))
                        .with("t", Wire::Const(Lit::F32(1.0)))
                        .with("cond", src),
                );
                Wire::from(&id("sel"))
            }
            Ty::Scalar(_) => {
                g.nodes
                    .push(Node::new(&id("cast"), Op::Cast(Ty::F32)).with("v", src));
                Wire::from(&id("cast"))
            }
            Ty::Vec(n, prism_nodes::Scalar::F32) => {
                g.nodes.push(
                    Node::new(&id("dot"), Op::Dot)
                        .with("a", src.clone())
                        .with("b", src),
                );
                let _ = n;
                Wire::from(&id("dot"))
            }
            Ty::Vec(n, prism_nodes::Scalar::Bool) => {
                g.nodes.push(Node::new(&id("any"), Op::Any).with("v", src));
                g.nodes.push(
                    Node::new(&id("sel"), Op::Select)
                        .with("f", Wire::Const(Lit::F32(0.0)))
                        .with("t", Wire::Const(Lit::F32(1.0)))
                        .with("cond", Wire::from(&id("any"))),
                );
                let _ = n;
                Wire::from(&id("sel"))
            }
            Ty::Vec(n, _) => {
                g.nodes
                    .push(Node::new(&id("cast"), Op::Cast(Ty::float(n))).with("v", src));
                g.nodes.push(
                    Node::new(&id("dot"), Op::Dot)
                        .with("a", Wire::from(&id("cast")))
                        .with("b", Wire::from(&id("cast"))),
                );
                Wire::from(&id("dot"))
            }
            Ty::Mat(_) => {
                g.nodes
                    .push(Node::new(&id("det"), Op::Determinant).with("m", src));
                Wire::from(&id("det"))
            }
            Ty::Texture(_) | Ty::Color => unreachable!("no function returns this"),
        };
        terms.push(float);
    }
    let mut sum = terms.remove(0);
    for (k, t) in terms.into_iter().enumerate() {
        let id = format!("sum{k}");
        g.nodes
            .push(Node::new(&id, Op::Add).with("a", sum).with("b", t));
        sum = Wire::from(&id);
    }
    g.nodes
        .push(Node::new("out", Op::SurfaceOutput).with("roughness", sum));
    g
}

/// The prism_shader::LIBRARY module a path belongs to (the modules naga can compose here: the
/// others import Bevy).
fn in_shader_library(path: &str) -> bool {
    let (module, _) = path.rsplit_once("::").unwrap();
    LIBRARY.iter().any(|(m, _)| *m == module)
}

/// One node per function of the `bevy_prism::*` library, with its default inputs: every function
/// that is a node compiles, and the text composes and validates with naga against the real
/// `surface@1` and the real library. The functions of the other stages (`light`, `ambient`,
/// `compute`) are refused by the compiler, with a `graph::stage` error that names the chain.
#[test]
fn every_library_node_compiles_and_validates_with_naga() {
    let lib = library();
    let mut checked = 0;
    let mut refused = 0;
    let mut composed = 0;
    for sig in lib.iter() {
        let g = graph_of_node(sig);
        let c = compile(
            &g,
            &lib,
            &CompileOptions {
                path: "materials/probe.pgraph".into(),
                ..Default::default()
            },
        );
        if !matches!(
            sig.stage,
            StageReq::Any | StageReq::Fragment | StageReq::Vertex
        ) {
            assert!(
                !c.ok(),
                "{} is a {} node: the surface chain must refuse it",
                sig.path,
                sig.stage.name()
            );
            assert!(
                c.errors().any(|d| d.code == "graph::stage"),
                "{}: {:?}",
                sig.path,
                c.diagnostics
            );
            refused += 1;
            continue;
        }
        assert!(c.ok(), "{}: {:?}\n{}", sig.path, c.diagnostics, c.wesl);
        assert!(
            c.wesl
                .contains(&format!("import {}", sig.split_path().unwrap().0)),
            "{}: the compiler adds the import\n{}",
            sig.path,
            c.wesl
        );
        checked += 1;
        if in_shader_library(&sig.path) {
            validate("probe", &g, &c.wesl);
            composed += 1;
        }
    }
    println!(
        "{} library nodes: {checked} compile, {composed} also validate with naga, {refused} refused by stage",
        lib.len()
    );
    assert!(
        composed >= 110,
        "only {composed} functions of prism_shader::LIBRARY were composed"
    );
}

/// The sample lives in three places that must stay one text: the golden of `prism_nodes`, the
/// asset of these tests, and the asset of the `graph_moss` example (and its twin and instances).
#[test]
fn the_sample_has_one_text() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let read =
        |p: PathBuf| std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let golden = golden("moss_stone.pgraph");
    assert_eq!(
        read(root.join("assets/materials/moss_stone.pgraph")),
        golden,
        "assets/materials/moss_stone.pgraph"
    );
    for file in [
        "moss_stone.pgraph",
        "moss_stone_ref.wesl",
        "moss_stone_ref.mat.ron",
        "moss_stone_mat.mat.ron",
    ] {
        assert_eq!(
            read(root.join("../bevy_prism/assets/materials").join(file)),
            read(root.join("assets/materials").join(file)),
            "bevy_prism/assets/materials/{file} differs from prism_asset's"
        );
    }
}
