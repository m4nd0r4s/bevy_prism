// Módulo do USUÁRIO de `SubsurfaceMat` (tests/surface_features.rs): feature `subsurface`
// (transmissão difusa).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::subsurface_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = subsurface_mat::params.base_color.rgb;
    s.roughness = subsurface_mat::params.roughness;
    s.subsurface = subsurface_mat::params.subsurface;
    s.thickness = subsurface_mat::params.thickness;
    return s;
}
