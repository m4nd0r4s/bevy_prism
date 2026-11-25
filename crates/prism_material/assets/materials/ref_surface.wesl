// Módulo do USUÁRIO do material de referência (tests/surface_reference.rs): reproduz um
// StandardMaterial a partir dos params. Contrato surface@1; nada do bevy_pbr.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import prism_generated::ref_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = ref_mat::params.base_color.rgb;
    s.alpha = ref_mat::params.base_color.a;
    s.metallic = ref_mat::params.metallic;
    s.roughness = ref_mat::params.roughness;
    s.reflectance = ref_mat::params.reflectance;
    s.emissive = ref_mat::params.emissive.rgb;
    // mode 1: máscara de alpha em xadrez 8×8 no UV (= a textura `checker` nearest do preview).
    if ref_mat::params.mode == 1u {
        let cell = vec2<u32>(floor(in.uv * 8.0));
        if ((cell.x + cell.y) & 1u) == 1u {
            s.alpha = 0.0;
        }
    }
    return s;
}

// Usado só pela variante com hook (ref_mat_hook): identidade pelo caminho do contrato.
fn vertex(in: VertexInput) -> VertexOut {
    return default_vertex(in);
}
