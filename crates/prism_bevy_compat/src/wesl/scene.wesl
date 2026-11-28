// bevy_prism::scene — o que a cena já desenhou, lido por um material (docs/fase-5-design.md §3.1,
// backend de material; o backend do pós vem com o PostProcessMaterial). Registrado pelo
// `prism_material` (PrismMaterialPlugin). Só a compat pode importar bevy_pbr. As funções puras
// (para kernels) estão em `bevy_prism::scene::math` (prism_shader).
//
// | Função | Fonte | Sem a fonte |
// |---|---|---|
// | has_depth(), depth_raw(frag), depth_linear(frag) | depth do prepass (DepthPrepass, Msaa::Off, material com prepass = false) | false, 0, SCENE_DEPTH_NONE |
// | fragment_depth_linear(frag) | frag.z do próprio fragmento | 0 (no prepass) |
// | has_normal(), normal(frag) | normal do prepass, mundo (NormalPrepass) | false, (0, 0, 0) |
// | has_motion(), motion(frag) | motion vectors do prepass, uv/frame (MotionVectorPrepass) | false, (0, 0) |
// | has_color(), color(uv) | view_transmission_texture (ScreenSpaceTransmission na câmera; o material precisa de #[material(reads_scene_color)] para desenhar depois dos opacos) | false, (0, 0, 0) |
// | world_position(frag) | view.world_from_clip × (ndc, depth do prepass) | ponto do raio do pixel a SCENE_DEPTH_NONE |
// | screen_uv(frag) | (frag.xy − viewport.xy) / viewport.zw | — |
//
// `frag` é o @builtin(position) do fragmento (`SurfaceInput.frag_coord`). Os nomes da Fase 3
// (`has_scene_depth`, `scene_depth_linear`) continuam valendo.
import bevy_prism::scene::math;
@if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED)
import bevy_pbr::prepass::utils::prepass_depth;
@if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED)
import bevy_pbr::prepass::utils::prepass_normal;
@if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED)
import bevy_pbr::prepass::utils::prepass_motion_vector;
@if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE)
import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;
import bevy_pbr::render::mesh_view_bindings::view;

const SCENE_DEPTH_NONE: f32 = 1.0e9;

fn has_depth() -> bool {
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return true;
    }
    return false;
}

// Depth do prepass em NDC (Z invertido: 1 = plano próximo, 0 = infinito/céu); 0 sem prepass.
fn depth_raw(frag: vec4<f32>) -> f32 {
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return prepass_depth(frag, 0u);
    }
    return 0.0;
}

// Distância (m, ao longo da view) da superfície opaca atrás do fragmento.
fn depth_linear(frag: vec4<f32>) -> f32 {
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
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
    @if(!PREPASS_PIPELINE) {
        return -depth_ndc_to_view_z(frag.z);
    }
    return 0.0;
}

fn has_normal() -> bool {
    @if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return true;
    }
    return false;
}

// Normal (mundo, normalizada) da superfície opaca atrás do fragmento.
fn normal(frag: vec4<f32>) -> vec3<f32> {
    @if(NORMAL_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return prepass_normal(frag, 0u);
    }
    return vec3<f32>(0.0);
}

fn has_motion() -> bool {
    @if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return true;
    }
    return false;
}

// Movimento na tela da superfície atrás do fragmento: uv deste frame − uv do anterior.
fn motion(frag: vec4<f32>) -> vec2<f32> {
    @if(MOTION_VECTOR_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return prepass_motion_vector(frag, 0u);
    }
    return vec2<f32>(0.0);
}

fn has_color() -> bool {
    @if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE) {
        return true;
    }
    return false;
}

// Cor da cena (os opacos, já com a exposição) em `uv` (0..1 na viewport).
fn color(uv: vec2<f32>) -> vec3<f32> {
    @if(VIEW_TRANSMISSION_TEXTURE && !PREPASS_PIPELINE) {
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

// --- Nomes da Fase 3 (exemplo water) ---

fn has_scene_depth() -> bool {
    return has_depth();
}

fn scene_depth_linear(frag_coord: vec4<f32>) -> f32 {
    return depth_linear(frag_coord);
}
