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
use prism_nodes::{CompileOptions, Graph, NodeLibrary, Ty, compile, parse};
use prism_shader::library::LIBRARY;
use prism_shader::{GeneratedModules, ShaderDefVal, reflect};

fn golden(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../prism_nodes/tests/golden")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const GRAPHS: &[&str] = &["moss_stone", "wave", "rock_switches", "misc"];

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

/// Composes and validates `wesl` for every combination of the shader defs a graph can have.
fn validate(name: &str, g: &Graph, wesl: &str) -> usize {
    let path = format!("materials/{name}.pgraph");
    let m = material_of(g, &path);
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
    let mut n = 0;
    for mask in 0u32..(1 << defs.len()) {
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
        let mut shaders = Assets::<Shader>::default();
        let mut modules = GeneratedModules::default();
        modules.register(&mut shaders, SURFACE_MODULE, SURFACE_WESL);
        for (m, src) in LIBRARY {
            modules.register(&mut shaders, m, *src);
        }
        modules.register(&mut shaders, &module, source.clone());
        let user = shaders.add(Shader::from_wesl(probe(g, wesl), path.clone()));
        reflect(&shaders, &user, &shader_defs)
            .unwrap_or_else(|e| panic!("{name} with {shader_defs:?}: {e}\n{wesl}"));
        n += 1;
    }
    n
}

#[test]
fn every_golden_composes_and_validates_with_naga() {
    for name in GRAPHS {
        let g = parse(&golden(&format!("{name}.pgraph"))).unwrap();
        let c = compile(
            &g,
            &NodeLibrary::builtin(),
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

/// Every signature of the explicit library table is the function it names, in the WESL source
/// (names, order and types of the parameters, and the return type): the table cannot drift from
/// the library until the G2 scanner replaces it.
#[test]
fn the_library_table_is_the_wesl_library() {
    fn find<'a>(path: &str) -> (&'a str, String) {
        let (module, func) = path.rsplit_once("::").unwrap();
        let src = LIBRARY
            .iter()
            .find(|(m, _)| *m == module)
            .unwrap_or_else(|| panic!("module {module}"))
            .1;
        (src, func.to_string())
    }
    let lib = NodeLibrary::builtin();
    let mut checked = 0;
    for sig in lib.iter() {
        let (src, func) = find(&sig.path);
        let head = src
            .find(&format!("fn {func}("))
            .unwrap_or_else(|| panic!("{} is not in the library", sig.path));
        let rest = &src[head..];
        let open = rest.find('(').unwrap();
        // The parameter list ends at the matching `)`.
        let mut depth = 0;
        let mut close = 0;
        for (i, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let params_text = &rest[open + 1..close];
        let mut params: Vec<(String, String)> = Vec::new();
        let mut depth = 0;
        let mut cur = String::new();
        for c in params_text.chars().chain(std::iter::once(',')) {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            if c == ',' && depth == 0 {
                if let Some((n, t)) = cur.split_once(':') {
                    params.push((n.trim().to_string(), t.trim().replace(' ', "")));
                }
                cur.clear();
            } else {
                cur.push(c);
            }
        }
        // A texture port stands for the texture and its sampler.
        let mut expect: Vec<(String, String)> = Vec::new();
        for i in &sig.inputs {
            expect.push((i.name.clone(), i.ty.wgsl()));
            if i.ty.is_texture() {
                expect.push(("s".to_string(), "sampler".to_string()));
            }
        }
        assert_eq!(params, expect, "{}", sig.path);
        let ret = rest[close..]
            .split("->")
            .nth(1)
            .unwrap()
            .split('{')
            .next()
            .unwrap()
            .trim()
            .replace(' ', "");
        let want = sig.outputs[0].ty.wgsl();
        let want = if sig.outputs.len() > 1 {
            // `worley2` returns a `vec2` that two ports read by member.
            "vec2<f32>".to_string()
        } else {
            want
        };
        assert_eq!(ret, want, "{} return type", sig.path);
        checked += 1;
    }
    println!("library table: {checked} signatures match the WESL");
    assert!(checked >= 50, "only {checked} signatures");
}

/// The sample lives in three places that must stay one text: the golden of `prism_nodes`, the
/// asset of these tests, and the asset of the `graph_moss` example (and its twin and instances).
#[test]
fn the_sample_has_one_text() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let read =
        |p: PathBuf| std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let golden = golden("moss_stone.pgraph");
    for file in ["moss_stone.pgraph"] {
        assert_eq!(
            read(root.join("assets/materials").join(file)),
            golden,
            "assets/materials/{file}"
        );
    }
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
