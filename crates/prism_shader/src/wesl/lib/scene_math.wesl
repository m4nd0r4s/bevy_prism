// bevy_prism::scene::math — funções puras de câmera (docs/phase-5-design.md §3.1, §0.4 item 5):
// para kernels (que recebem o `view` e a depth pelos bindings #[view]/#[view(depth)]) e para o
// `bevy_prism::scene` dos materiais. Convenções do Bevy: uv (0,0) no canto superior esquerdo;
// NDC y para cima; Z invertido (1 = plano próximo, 0 = infinito na perspectiva infinita).

// Distância "sem superfície" (céu), a mesma do `bevy_prism::scene`.
const DEPTH_NONE: f32 = 1.0e9;

fn ndc_from_uv(uv: vec2<f32>) -> vec2<f32> {
    return uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
}

fn uv_from_ndc(ndc: vec2<f32>) -> vec2<f32> {
    return ndc * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
}

// Plano próximo de uma projeção perspectiva infinita com Z invertido (a do Bevy):
// `clip_from_view[3][2]`.
fn perspective_near(clip_from_view: mat4x4<f32>) -> f32 {
    return clip_from_view[3][2];
}

// Distância (m, ao longo da view) a partir da depth NDC de uma perspectiva infinita com Z
// invertido; `DEPTH_NONE` para depth ≤ 0 (céu).
fn linear_depth(ndc_z: f32, near: f32) -> f32 {
    if ndc_z <= 0.0 {
        return DEPTH_NONE;
    }
    return near / ndc_z;
}

// Posição no mundo do ponto em `uv` com depth NDC `ndc_z`.
fn world_position(world_from_clip: mat4x4<f32>, uv: vec2<f32>, ndc_z: f32) -> vec3<f32> {
    let p = world_from_clip * vec4<f32>(ndc_from_uv(uv), ndc_z, 1.0);
    return p.xyz / p.w;
}

// Projeta `p` (mundo): `(uv.x, uv.y, ndc_z)`.
fn project(clip_from_world: mat4x4<f32>, p: vec3<f32>) -> vec3<f32> {
    let c = clip_from_world * vec4<f32>(p, 1.0);
    let ndc = c.xyz / c.w;
    return vec3<f32>(uv_from_ndc(ndc.xy), ndc.z);
}
