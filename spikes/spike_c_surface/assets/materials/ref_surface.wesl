// Módulo do UTILIZADOR (contrato surface@1). Não importa nada do bevy_pbr.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import prism_generated::ref_mat::params;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = params.base_color.rgb;
    s.alpha = params.base_color.a;
    s.metallic = params.metallic;
    s.roughness = params.roughness;
    s.reflectance = params.reflectance;
    s.emissive = params.emissive.rgb;
    // mode 1: máscara em xadrez 8x8 no UV (equivalente a uma textura 8x8 nearest).
    if params.mode == 1u {
        let cell = vec2<u32>(floor(in.uv * 8.0));
        if ((cell.x + cell.y) & 1u) == 1u {
            s.alpha = 0.0;
        }
    }
    return s;
}

// mode 2: deslocamento de vértice ao longo da normal (mesma fórmula aplicada no CPU
// para o mesh de referência).
fn vertex(in: VertexInput) -> VertexOut {
    var o: VertexOut;
    o.local_position = in.local_position;
    o.local_normal = in.local_normal;
    if params.mode == 2u {
        o.local_position = in.local_position + in.local_normal * (0.12 * sin(in.local_position.y * 10.0));
    }
    return o;
}
