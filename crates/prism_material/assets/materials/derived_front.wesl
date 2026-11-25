// Módulo do USUÁRIO de `DerivedFront` (tests/surface_derive.rs): `cull = Front`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::derived_front;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = derived_front::params.base_color.rgb;
    s.metallic = derived_front::params.metallic;
    s.roughness = derived_front::params.roughness;
    s.reflectance = derived_front::params.reflectance;
    s.emissive = derived_front::params.emissive.rgb;
    return s;
}
