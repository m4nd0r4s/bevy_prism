// bevy_prism::post — entrada de um PostProcessMaterial (docs/phase-5-design.md §3.2–3.3).
// Registrado pelo `prism_material` (PrismMaterialPlugin). Só a compat pode importar bevy_render.
//
// `@group(0)` é do Prism (uma bind group por efeito e por frame, montada pelo executor):
//
// | binding | recurso | quando |
// |---|---|---|
// | 0 | `source`: a imagem da câmera antes deste efeito (`ViewTarget::post_process_write`) | sempre |
// | 1 | `source_sampler`: linear, clamp | sempre |
// | 2 | `view`: `bevy_render::view::View` (uniform dinâmico) | sempre |
// | 3 | `globals`: `bevy_render::globals::Globals` | sempre |
// | 4 | `depth_texture`: depth do prepass (`texture_depth_2d`) | `reads(depth)` (def `PRISM_POST_DEPTH`) |
// | 5 | `normal_texture`: normais do prepass (`texture_2d`, não filtrável) | `reads(normal)` (`PRISM_POST_NORMAL`) |
// | 6 | `motion_texture`: motion vectors do prepass (`texture_2d`, não filtrável) | `reads(motion)` (`PRISM_POST_MOTION`) |
//
// `@group(1)` é o do material (`prism_generated::<nome>`, gerado pelo derive). O usuário não lê
// estes bindings direto: usa o `PostInput` e o `bevy_prism::scene` (que lê depth/normal/motion
// daqui quando o def `PRISM_POST` está ligado).
import bevy_render::view::View;
import bevy_render::globals::Globals;

// O que o `post()` do usuário recebe.
struct PostInput {
    // 0..1 na imagem (0,0 = canto superior esquerdo).
    uv: vec2<f32>,
    // @builtin(position): centro do pixel em pixels (xy) do alvo.
    frag_coord: vec4<f32>,
    // A cor da imagem antes deste efeito em `uv` (= scene::color(uv)).
    color: vec4<f32>,
    // Tamanho do alvo em pixels.
    size: vec2<f32>,
    // Segundos desde o início (globals.time).
    time: f32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> view: View;
@group(0) @binding(3) var<uniform> globals: Globals;
@if(PRISM_POST_DEPTH)
@group(0) @binding(4) var depth_texture: texture_depth_2d;
@if(PRISM_POST_NORMAL)
@group(0) @binding(5) var normal_texture: texture_2d<f32>;
@if(PRISM_POST_MOTION)
@group(0) @binding(6) var motion_texture: texture_2d<f32>;

// A imagem de origem em `uv` (filtro linear, mip 0).
fn sample_source(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(source, source_sampler, uv, 0.0);
}

// A imagem de origem no pixel `p` (sem filtro; fora da imagem, a borda).
fn load_source(p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(source));
    return textureLoad(source, clamp(p, vec2<i32>(0), size - 1), 0);
}
