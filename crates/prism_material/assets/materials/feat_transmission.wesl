// Módulo do USUÁRIO de `TransmissionMat` (tests/surface_features.rs): feature `transmission`
// (transmissão especular: Transmissive3d, lê a textura de transmissão da view).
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
