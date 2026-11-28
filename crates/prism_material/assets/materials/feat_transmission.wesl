// USER module of `TransmissionMat` (tests/surface_features.rs): feature `transmission`
// (specular transmission: Transmissive3d, reads the view's transmission texture).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::transmission_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = transmission_mat::params.base_color.rgb;
    s.roughness = transmission_mat::params.roughness;
    s.transmission = transmission_mat::params.transmission;
    s.thickness = transmission_mat::params.thickness;
    s.ior = transmission_mat::params.ior;
    return s;
}
