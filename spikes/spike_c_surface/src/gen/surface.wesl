// bevy_prism::surface — contrato surface@1 (biblioteca estável do Prism, registada
// como "embedded://bevy_prism/surface.wesl" => módulo `bevy_prism::surface`).
// Não depende de nada do bevy_pbr: é isto que o utilizador importa.

const NORMAL_SPACE_TANGENT: u32 = 0u;
const NORMAL_SPACE_WORLD: u32 = 1u;

struct SurfaceInput {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    world_tangent: vec4<f32>,
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    color: vec4<f32>,
    view_dir: vec3<f32>,
    screen_uv: vec2<f32>,
    frag_coord: vec4<f32>,
    is_front_facing: bool,
    instance_index: u32,
    time: f32,
}

struct Surface {
    base_color: vec3<f32>,
    alpha: f32,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    normal: vec3<f32>,
    normal_space: u32,
    emissive: vec3<f32>,
    occlusion: f32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    anisotropy: f32,
    anisotropy_dir: vec2<f32>,
    transmission: f32,
    thickness: f32,
    ior: f32,
    subsurface: f32,
    subsurface_color: vec3<f32>,
    custom: vec4<f32>,
}

// Mesmos defaults do StandardMaterial (pbr_types::standard_material_new).
fn default_surface() -> Surface {
    var s: Surface;
    s.base_color = vec3<f32>(1.0);
    s.alpha = 1.0;
    s.metallic = 0.0;
    s.roughness = 0.5;
    s.reflectance = 0.5;
    s.normal = vec3<f32>(0.0, 0.0, 1.0);
    s.normal_space = NORMAL_SPACE_TANGENT;
    s.emissive = vec3<f32>(0.0);
    s.occlusion = 1.0;
    s.clearcoat = 0.0;
    s.clearcoat_roughness = 0.0;
    s.anisotropy = 0.0;
    s.anisotropy_dir = vec2<f32>(1.0, 0.0);
    s.transmission = 0.0;
    s.thickness = 0.0;
    s.ior = 1.5;
    s.subsurface = 0.0;
    s.subsurface_color = vec3<f32>(1.0);
    s.custom = vec4<f32>(0.0);
    return s;
}

// Hook opcional de vértice (espaço local, antes do world_from_local).
struct VertexInput {
    local_position: vec3<f32>,
    local_normal: vec3<f32>,
    uv: vec2<f32>,
    instance_index: u32,
    time: f32,
}

struct VertexOut {
    local_position: vec3<f32>,
    local_normal: vec3<f32>,
}
