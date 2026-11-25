// bevy_prism::surface — contrato surface@1 (docs/surface-contract.md).
//
// Biblioteca estável do Prism, registrada como `embedded://bevy_prism/surface.wesl`.
// NÃO importa nada do Bevy: é isto que o módulo `surface()`/`vertex()` do usuário importa.
// Regra para o usuário: criar `Surface`/`VertexOut` sempre por `default_surface()`/
// `default_vertex()`; construtor literal não é suportado e quebra entre minors (§2.4).

const SURFACE_CONTRACT_VERSION: u32 = 1u;

// Espaço de `Surface.normal`.
const NORMAL_SPACE_TANGENT: u32 = 0u;   // padrão: normal map em espaço tangente, (0,0,1) = sem perturbação
const NORMAL_SPACE_WORLD: u32 = 1u;

// Entrada de `surface()`: o fragmento, em espaço do mundo.
struct SurfaceInput {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,      // geométrica, normalizada, já corrigida para double-sided/back face
    world_tangent: vec4<f32>,     // (1,0,0,1) sem tangentes
    uv: vec2<f32>,                // (0,0) sem UV_0
    uv_b: vec2<f32>,              // = uv sem UV_1
    color: vec4<f32>,             // (1,1,1,1) sem cor de vértice
    view_dir: vec3<f32>,          // do fragmento para a câmera (V do Bevy)
    screen_uv: vec2<f32>,         // [0,1] no viewport
    frag_coord: vec4<f32>,        // @builtin(position)
    is_front_facing: bool,
    instance_index: u32,          // índice da instância do USUÁRIO: GpuInstances → instância; mesh comum → 0
    tag: u32,                     // MeshTag (ou slot do #[instance])
    time: f32,                    // globals.time do Bevy
}

// Saída de `surface()`: parâmetros PBR (mesma semântica do StandardMaterial).
struct Surface {
    base_color: vec3<f32>,
    alpha: f32,
    metallic: f32,
    roughness: f32,               // perceptual
    reflectance: f32,
    normal: vec3<f32>,
    normal_space: u32,
    emissive: vec3<f32>,
    occlusion: f32,
    clearcoat: f32,               // feature `clearcoat`
    clearcoat_roughness: f32,
    anisotropy: f32,              // feature `anisotropy`
    anisotropy_dir: vec2<f32>,
    transmission: f32,            // feature `transmission`
    thickness: f32,
    ior: f32,
    subsurface: f32,              // feature `subsurface` (= diffuse transmission)
    custom: vec4<f32>,            // livre: lido pelo light() (Fase 5) e pelo inspetor; ignorado pelo Lit
}

// Mesmos defaults do StandardMaterial (pbr_types::standard_material_new, Bevy 0.20.1).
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
    s.clearcoat_roughness = 0.5;
    s.anisotropy = 0.0;
    s.anisotropy_dir = vec2<f32>(1.0, 0.0);
    s.transmission = 0.0;
    s.thickness = 0.0;
    s.ior = 1.5;
    s.subsurface = 0.0;
    s.custom = vec4<f32>(0.0);
    return s;
}

// Entrada de `vertex()`: o vértice em espaço local + as matrizes da mesh.
struct VertexInput {
    local_position: vec3<f32>,
    local_normal: vec3<f32>,      // (0,1,0) se a mesh não tiver normais
    local_tangent: vec4<f32>,     // (1,0,0,1) sem tangentes
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    color: vec4<f32>,
    world_from_local: mat4x4<f32>,     // já com skinning, se houver
    normal_from_local: mat3x3<f32>,    // inversa-transposta (com escala não uniforme)
    instance_index: u32,               // mesmo significado do SurfaceInput
    tag: u32,
    time: f32,                         // no motion-vector prepass: tempo do frame anterior
}

// Saída de `vertex()`: em espaço do MUNDO.
struct VertexOut {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    world_tangent: vec4<f32>,
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    color: vec4<f32>,
}

fn local_to_world(in: VertexInput, p: vec3<f32>) -> vec3<f32> {
    return (in.world_from_local * vec4<f32>(p, 1.0)).xyz;
}

// Normal local → mundo (normalizada; uma normal nula continua nula, como no Bevy).
fn local_to_world_normal(in: VertexInput, n: vec3<f32>) -> vec3<f32> {
    if all(n == vec3<f32>(0.0)) {
        return n;
    }
    return normalize(in.normal_from_local * n);
}

// Tangente local → mundo (w preservado; o sinal do determinante é aplicado pelo template).
fn local_to_world_tangent(in: VertexInput, t: vec4<f32>) -> vec4<f32> {
    if all(t == vec4<f32>(0.0)) {
        return t;
    }
    let m = mat3x3<f32>(in.world_from_local[0].xyz, in.world_from_local[1].xyz, in.world_from_local[2].xyz);
    return vec4<f32>(normalize(m * t.xyz), t.w);
}

// Transforma local → mundo com as matrizes do input (o que o Bevy faria sem hook).
fn default_vertex(in: VertexInput) -> VertexOut {
    var o: VertexOut;
    o.world_position = local_to_world(in, in.local_position);
    o.world_normal = local_to_world_normal(in, in.local_normal);
    o.world_tangent = local_to_world_tangent(in, in.local_tangent);
    o.uv = in.uv;
    o.uv_b = in.uv_b;
    o.color = in.color;
    return o;
}
