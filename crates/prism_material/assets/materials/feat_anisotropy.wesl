// Módulo do USUÁRIO de `AnisoMat` (tests/surface_features.rs): feature `anisotropy` (a mesh
// precisa de tangentes).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::aniso_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = aniso_mat::params.base_color.rgb;
    s.metallic = aniso_mat::params.metallic;
    s.roughness = aniso_mat::params.roughness;
    s.anisotropy = aniso_mat::params.anisotropy;
    s.anisotropy_dir = aniso_mat::params.anisotropy_dir;
    return s;
}
