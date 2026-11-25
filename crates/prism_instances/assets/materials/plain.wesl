// Módulo do USUÁRIO de `PlainMat` (tests/gpu_mesh.rs): cor e rugosidade dos params, com um
// realce pela UV (para a comparação ver a UV gerada na GPU).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::plain_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = plain_mat::params.color.rgb * (0.6 + 0.4 * in.uv.x);
    s.roughness = plain_mat::params.roughness;
    return s;
}
