// Módulo do USUÁRIO de `DerivedGlobals` (tests/surface_derive.rs): um MaterialGlobals
// (`globals(Tint)`, binding 110) e um #[storage(read)].
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::globals::tint::tint;
import prism_generated::derived_globals;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let c = derived_globals::colors[derived_globals::params.index] * tint.color;
    s.base_color = c.rgb;
    s.alpha = c.a;
    s.metallic = derived_globals::params.metallic;
    s.roughness = derived_globals::params.roughness;
    s.reflectance = derived_globals::params.reflectance;
    s.emissive = derived_globals::params.emissive.rgb;
    return s;
}
