// USER module of `PlainMat` (tests/gpu_mesh.rs): color and roughness from the params, with a
// UV-based highlight (so the comparison sees the UV generated on the GPU).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::plain_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = plain_mat::params.color.rgb * (0.6 + 0.4 * in.uv.x);
    s.roughness = plain_mat::params.roughness;
    return s;
}
