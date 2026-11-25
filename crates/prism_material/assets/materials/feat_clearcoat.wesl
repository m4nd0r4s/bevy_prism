// Módulo do USUÁRIO de `ClearcoatMat` (tests/surface_features.rs): feature `clearcoat`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::clearcoat_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = clearcoat_mat::params.base_color.rgb;
    s.metallic = clearcoat_mat::params.metallic;
    s.roughness = clearcoat_mat::params.roughness;
    s.clearcoat = clearcoat_mat::params.clearcoat;
    s.clearcoat_roughness = clearcoat_mat::params.clearcoat_roughness;
    return s;
}
