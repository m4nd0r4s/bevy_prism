// Módulo do USUÁRIO de tests/surface_vertex.rs (`WaveVary`): a mesma onda do wave.wesl e
// `Varyings` próprios (um vec3 interpolado e um u32 flat) que chegam ao surface() em todos os
// passes. Equivale a um StandardMaterial branco numa mesh deslocada na CPU com cor de vértice.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, local_to_world};
import prism_generated::wave_vary;

struct Varyings {
    tint: vec3<f32>,
    band: u32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var out = default_vertex(in);
    let d = wave_vary::params.amp * sin(wave_vary::params.freq * in.local_position.y);
    out.world_position = local_to_world(in, in.local_position + in.local_normal * d);
    (*v).tint = vec3<f32>(0.5) + 0.5 * in.local_normal;
    (*v).band = 2u;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    s.base_color = v.tint * (f32(v.band) * 0.5);
    s.roughness = wave_vary::params.roughness;
    return s;
}
