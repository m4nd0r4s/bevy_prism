// Módulo do USUÁRIO de tests/surface_vertex.rs (`WaveMat`): hook vertex() NÃO identidade.
// Desloca cada vértice ao longo da NORMAL local (onda em y). No prepass só-de-profundidade e nas
// sombras a normal só existe com PRISM_PREPASS_NORMALS (§3.3); sem ela a sombra sairia errada.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, local_to_world};
import prism_generated::wave_mat;

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let d = wave_mat::params.amp * sin(wave_mat::params.freq * in.local_position.y);
    out.world_position = local_to_world(in, in.local_position + in.local_normal * d);
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = wave_mat::params.base_color.rgb;
    s.metallic = wave_mat::params.metallic;
    s.roughness = wave_mat::params.roughness;
    s.reflectance = wave_mat::params.reflectance;
    return s;
}
