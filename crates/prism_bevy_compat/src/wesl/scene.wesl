// bevy_prism::scene — parte mínima (prism-aov.19): profundidade da cena no main pass.
// Registrado pelo `prism_material` (PrismMaterialPlugin). Só a compat pode importar bevy_pbr.
//
// - `scene_depth_linear(frag_coord)`: distância (m, ao longo da view) da superfície OPACA atrás do
//   fragmento, lida da depth do prepass. Exige `DepthPrepass` na câmera, `Msaa::Off` e um material
//   com `prepass = false` (senão a depth lida é a do próprio material). Sem depth do prepass (ou
//   fora do main pass), devolve `SCENE_DEPTH_NONE`.
// - `fragment_depth_linear(frag_coord)`: a mesma distância para o próprio fragmento.
// - `has_scene_depth()`: `true` quando a depth do prepass está ligada neste pipeline.
@if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED)
import bevy_pbr::prepass::utils::prepass_depth;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;

const SCENE_DEPTH_NONE: f32 = 1.0e9;

fn has_scene_depth() -> bool {
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        return true;
    }
    return false;
}

fn scene_depth_linear(frag_coord: vec4<f32>) -> f32 {
    @if(DEPTH_PREPASS && !PREPASS_PIPELINE && !MULTISAMPLED) {
        let d = prepass_depth(frag_coord, 0u);
        if d <= 0.0 {
            return SCENE_DEPTH_NONE; // céu (Z invertido: 0 = infinito)
        }
        return -depth_ndc_to_view_z(d);
    }
    return SCENE_DEPTH_NONE;
}

fn fragment_depth_linear(frag_coord: vec4<f32>) -> f32 {
    @if(!PREPASS_PIPELINE) {
        return -depth_ndc_to_view_z(frag_coord.z);
    }
    return 0.0;
}
