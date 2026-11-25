// Módulo do USUÁRIO de `DerivedUnlit` (tests/surface_derive.rs): `model = Unlit`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::derived_unlit;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = derived_unlit::params.base_color.rgb;
    s.alpha = derived_unlit::params.base_color.a;
    s.emissive = derived_unlit::params.emissive.rgb;
    return s;
}
