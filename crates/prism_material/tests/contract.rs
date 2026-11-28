//! `surface@1` contract (CPU only): the module composes and validates in naga, and the doc agrees with it.

use bevy::prelude::*;
use prism_material::{SURFACE_CONTRACT_VERSION, SURFACE_MODULE, SURFACE_WESL};
use prism_shader::{GeneratedModules, reflect};

/// A minimal user module that uses the whole contract.
const USER: &str = "
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface,
    default_vertex, local_to_world, local_to_world_normal, NORMAL_SPACE_WORLD, SURFACE_CONTRACT_VERSION};

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = in.color.rgb * f32(SURFACE_CONTRACT_VERSION);
    s.normal = in.world_normal;
    s.normal_space = NORMAL_SPACE_WORLD;
    s.custom = vec4<f32>(in.time, f32(in.tag), f32(in.instance_index), select(0.0, 1.0, in.is_front_facing));
    return s;
}

fn vertex(in: VertexInput) -> VertexOut {
    var o = default_vertex(in);
    o.world_position = local_to_world(in, in.local_position + in.local_normal * 0.1);
    o.world_normal = local_to_world_normal(in, in.local_normal);
    return o;
}

@group(0) @binding(0) var<storage, read_write> out_s: array<vec4<f32>>;

@compute @workgroup_size(1)
fn main() {
    var si: SurfaceInput;
    si.color = vec4<f32>(1.0);
    si.world_normal = vec3<f32>(0.0, 1.0, 0.0);
    let s = surface(si);
    var vi: VertexInput;
    vi.world_from_local = mat4x4<f32>(vec4(1.0, 0.0, 0.0, 0.0), vec4(0.0, 1.0, 0.0, 0.0), vec4(0.0, 0.0, 1.0, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
    vi.normal_from_local = mat3x3<f32>(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));
    let v = vertex(vi);
    out_s[0] = vec4<f32>(s.base_color, s.alpha) + vec4<f32>(v.world_position, 0.0) + s.custom;
}
";

#[test]
fn surface_module_composes_and_validates() {
    let mut shaders = Assets::<Shader>::default();
    let mut modules = GeneratedModules::default();
    modules.register(&mut shaders, SURFACE_MODULE, SURFACE_WESL);
    let user = shaders.add(Shader::from_wesl(USER, "materials/user.wesl"));
    let r = reflect(&shaders, &user, &[]).unwrap_or_else(|e| panic!("{e}"));
    assert!(r.entry_points.iter().any(|e| e.name == "main"));
}

#[test]
fn doc_and_module_agree_on_version() {
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/surface-contract.md"
    ))
    .expect("docs/surface-contract.md");
    let line = format!("const SURFACE_CONTRACT_VERSION: u32 = {SURFACE_CONTRACT_VERSION}u;");
    assert!(doc.contains(&line), "the doc does not declare `{line}`");
    assert!(SURFACE_WESL.contains(&line));
    assert!(doc.contains(&format!("surface@{SURFACE_CONTRACT_VERSION}")));
    // Every field of the contract structs appears in the doc.
    for field in [
        "world_position",
        "world_normal",
        "world_tangent",
        "uv_b",
        "view_dir",
        "screen_uv",
        "frag_coord",
        "is_front_facing",
        "instance_index",
        "tag",
        "base_color",
        "metallic",
        "roughness",
        "reflectance",
        "normal_space",
        "emissive",
        "occlusion",
        "clearcoat_roughness",
        "anisotropy_dir",
        "transmission",
        "thickness",
        "ior",
        "subsurface",
        "custom",
        "local_position",
        "local_normal",
        "local_tangent",
        "world_from_local",
        "normal_from_local",
    ] {
        assert!(doc.contains(field), "field `{field}` missing from the doc");
        assert!(
            SURFACE_WESL.contains(field),
            "field `{field}` missing from the module"
        );
    }
}

#[test]
fn doc_and_light_module_agree() {
    use prism_material::{LIGHT_CONTRACT_VERSION, LIGHT_WESL};
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/surface-contract.md"
    ))
    .expect("docs/surface-contract.md");
    let line = format!("const LIGHT_CONTRACT_VERSION: u32 = {LIGHT_CONTRACT_VERSION}u;");
    assert!(doc.contains(&line), "the doc does not declare `{line}`");
    assert!(LIGHT_WESL.contains(&line));
    assert!(doc.contains(&format!("light@{LIGHT_CONTRACT_VERSION}")));
    for field in [
        "kind",
        "index",
        "radiance",
        "shadow",
        "world_position",
        "diffuse_occlusion",
        "specular_occlusion",
        "screen_uv",
        "LIGHT_KIND_RECT",
    ] {
        assert!(LIGHT_WESL.contains(field), "light.wesl lacks `{field}`");
        assert!(
            doc.contains(&format!("`{field}`")),
            "the doc does not mention `{field}`"
        );
    }
}

#[test]
fn light_module_composes_and_validates() {
    use prism_material::{LIGHT_MODULE, LIGHT_WESL};
    let user = "
import bevy_prism::surface::{Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput, LIGHT_KIND_POINT, LIGHT_CONTRACT_VERSION};

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let k = select(0.5, 1.0, l.kind == LIGHT_KIND_POINT) * f32(LIGHT_CONTRACT_VERSION);
    return s.base_color * l.radiance * saturate(dot(l.N, l.L)) * l.shadow * k;
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return s.base_color * a.diffuse_occlusion * a.specular_occlusion + vec3(a.screen_uv, 0.0);
}

@group(0) @binding(0) var<storage, read_write> out_c: array<vec4<f32>>;

@compute @workgroup_size(1)
fn main() {
    var l: LightInput;
    l.radiance = vec3<f32>(1.0);
    var a: AmbientInput;
    let s = default_surface();
    out_c[0] = vec4<f32>(light(l, s) + ambient(a, s), 1.0);
}
";
    let mut shaders = Assets::<Shader>::default();
    let mut modules = GeneratedModules::default();
    modules.register(&mut shaders, SURFACE_MODULE, SURFACE_WESL);
    modules.register(&mut shaders, LIGHT_MODULE, LIGHT_WESL);
    let user = shaders.add(Shader::from_wesl(user, "materials/light_user.wesl"));
    let r = reflect(&shaders, &user, &[]).unwrap_or_else(|e| panic!("{e}"));
    assert!(r.entry_points.iter().any(|e| e.name == "main"));
}
