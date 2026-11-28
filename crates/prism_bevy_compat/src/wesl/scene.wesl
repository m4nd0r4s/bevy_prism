// bevy_prism::scene — o que a cena já desenhou, lido por um material ou por um
// PostProcessMaterial (docs/phase-5-design.md §3.1). Registrado pelo `prism_material`
// (PrismMaterialPlugin). Só a compat pode importar bevy_pbr. As funções puras (para kernels)
// estão em `bevy_prism::scene::math` (prism_shader).
//
// Dois backends pelo def do pipeline, com a mesma API:
//
// | Função | Material (main pass) | Pós (def `PRISM_POST`) | Sem a fonte |
// |---|---|---|---|
// | has_depth(), depth_raw(frag), depth_linear(frag) | depth do prepass (DepthPrepass, Msaa::Off, material com prepass = false) | binding de depth do pós (`reads(depth)`) | false, 0, SCENE_DEPTH_NONE |
// | fragment_depth_linear(frag) | frag.z do próprio fragmento | — | 0 (prepass e pós) |
// | has_normal(), normal(frag) | normal do prepass, mundo (NormalPrepass) | binding de normal (`reads(normal)`) | false, (0, 0, 0) |
// | has_motion(), motion(frag) | motion vectors do prepass, uv/frame (MotionVectorPrepass) | binding de motion (`reads(motion)`) | false, (0, 0) |
// | has_color(), color(uv) | view_transmission_texture (ScreenSpaceTransmission na câmera; o material precisa de #[material(reads_scene_color)] para desenhar depois dos opacos) | a imagem de origem do efeito (sempre) | false, (0, 0, 0) |
// | world_position(frag) | view.world_from_clip × (ndc, depth do prepass) | idem, com a `view` do pós | ponto do raio do pixel a SCENE_DEPTH_NONE |
// | screen_uv(frag) | (frag.xy − viewport.xy) / viewport.zw | idem | — |
// | camera_position(), camera_right(), camera_up(), camera_forward() | `view` do material | `view` do pós | — |
//
// `frag` é o @builtin(position) do fragmento (`SurfaceInput.frag_coord`, `PostInput.frag_coord`).
// No pós, a câmera sem o prepass que o efeito declara em `reads(..)` não roda o efeito (aviso);
// as funções de algo que o efeito não declarou devolvem o fallback. Os nomes da Fase 3
// (`has_scene_depth`, `scene_depth_linear`) continuam valendo.
import bevy_prism::scene::math;
@if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST)
import bevy_pbr::prepass::utils::prepass_depth;
@if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST)
import bevy_pbr::prepass::utils::prepass_normal;
@if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST)
import bevy_pbr::prepass::utils::prepass_motion_vector;
@if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE && !PRISM_POST)
import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
@if(!PREPASS_PIPELINE && !PRISM_POST)
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;
@if(!PRISM_POST)
import bevy_pbr::render::mesh_view_bindings::view;
@if(PRISM_POST)
import bevy_prism::post;
@if(PRISM_POST)
import bevy_prism::post::view;

const SCENE_DEPTH_NONE: f32 = 1.0e9;

fn has_depth() -> bool {
    @if(PRISM_POST_DEPTH) {
        return true;
    }
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return true;
    }
    return false;
}

// Depth do prepass em NDC (Z invertido: 1 = plano próximo, 0 = infinito/céu); 0 sem prepass.
fn depth_raw(frag: vec4<f32>) -> f32 {
    @if(PRISM_POST_DEPTH) {
        return textureLoad(post::depth_texture, vec2<i32>(frag.xy), 0);
    }
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return prepass_depth(frag, 0u);
    }
    return 0.0;
}

// Distância (m, ao longo da view) da superfície opaca atrás do fragmento.
fn depth_linear(frag: vec4<f32>) -> f32 {
    @if(PRISM_POST_DEPTH) {
        let d = textureLoad(post::depth_texture, vec2<i32>(frag.xy), 0);
        if d <= 0.0 {
            return SCENE_DEPTH_NONE; // céu
        }
        return -post_view_z(d);
    }
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        let d = prepass_depth(frag, 0u);
        if d <= 0.0 {
            return SCENE_DEPTH_NONE; // céu
        }
        return -depth_ndc_to_view_z(d);
    }
    return SCENE_DEPTH_NONE;
}

// A mesma distância para o próprio fragmento.
fn fragment_depth_linear(frag: vec4<f32>) -> f32 {
    @if(!PREPASS_PIPELINE && !PRISM_POST) {
        return -depth_ndc_to_view_z(frag.z);
    }
    return 0.0;
}

fn has_normal() -> bool {
    @if(PRISM_POST_NORMAL) {
        return true;
    }
    @if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return true;
    }
    return false;
}

// Normal (mundo, normalizada) da superfície opaca atrás do fragmento.
fn normal(frag: vec4<f32>) -> vec3<f32> {
    @if(PRISM_POST_NORMAL) {
        let n = textureLoad(post::normal_texture, vec2<i32>(frag.xy), 0);
        return normalize(n.xyz * 2.0 - vec3(1.0));
    }
    @if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return prepass_normal(frag, 0u);
    }
    return vec3<f32>(0.0);
}

fn has_motion() -> bool {
    @if(PRISM_POST_MOTION) {
        return true;
    }
    @if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return true;
    }
    return false;
}

// Movimento na tela da superfície atrás do fragmento: uv deste frame − uv do anterior.
fn motion(frag: vec4<f32>) -> vec2<f32> {
    @if(PRISM_POST_MOTION) {
        return textureLoad(post::motion_texture, vec2<i32>(frag.xy), 0).rg;
    }
    @if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED && !PRISM_POST) {
        return prepass_motion_vector(frag, 0u);
    }
    return vec2<f32>(0.0);
}

fn has_color() -> bool {
    @if(PRISM_POST) {
        return true;
    }
    @if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE && !PRISM_POST) {
        return true;
    }
    return false;
}

// Cor da cena em `uv` (0..1 na viewport): no material, os opacos já com a exposição; no pós, a
// imagem antes deste efeito.
fn color(uv: vec2<f32>) -> vec3<f32> {
    @if(PRISM_POST) {
        return post::sample_source(uv).rgb;
    }
    @if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE && !PRISM_POST) {
        return textureSampleLevel(view_transmission_texture, view_transmission_sampler, uv, 0.0).rgb;
    }
    return vec3<f32>(0.0);
}

fn screen_uv(frag: vec4<f32>) -> vec2<f32> {
    return (frag.xy - view.viewport.xy) / view.viewport.zw;
}

// Posição no mundo da superfície opaca atrás do fragmento (sem depth: o ponto do raio do pixel a
// SCENE_DEPTH_NONE metros da câmera, ao longo da view).
fn world_position(frag: vec4<f32>) -> vec3<f32> {
    let uv = screen_uv(frag);
    let d = depth_raw(frag);
    if d > 0.0 {
        return math::world_position(view.world_from_clip, uv, d);
    }
    let near_point = math::world_position(view.world_from_clip, uv, 1.0);
    let dir = normalize(near_point - view.world_position);
    let forward = -normalize(view.world_from_view[2].xyz);
    return view.world_position + dir * (SCENE_DEPTH_NONE / max(dot(dir, forward), 1.0e-6));
}

// z de view (negativo à frente) de uma depth NDC, com a `view` do pós: a mesma conta do
// `depth_ndc_to_view_z` do Bevy (perspectiva: −near/ndc; ortográfica pela matriz).
fn post_view_z(ndc_depth: f32) -> f32 {
    let p = view.clip_from_view;
    if p[3][3] == 1.0 {
        return -(p[3][2] - ndc_depth) / p[2][2];
    }
    return -p[3][2] / ndc_depth;
}

// Câmera da view (as duas backends): posição e eixos no mundo (`world_from_view`). Usáveis no
// `vertex()` de um material (billboards do prism_vfx, `bevy_prism::vfx::draw`).
fn camera_position() -> vec3<f32> {
    return view.world_position;
}

fn camera_right() -> vec3<f32> {
    return normalize(view.world_from_view[0].xyz);
}

fn camera_up() -> vec3<f32> {
    return normalize(view.world_from_view[1].xyz);
}

// Para onde a câmera olha (−z da view).
fn camera_forward() -> vec3<f32> {
    return -normalize(view.world_from_view[2].xyz);
}

// --- Nomes da Fase 3 (exemplo water) ---

fn has_scene_depth() -> bool {
    return has_depth();
}

fn scene_depth_linear(frag_coord: vec4<f32>) -> f32 {
    return depth_linear(frag_coord);
}
