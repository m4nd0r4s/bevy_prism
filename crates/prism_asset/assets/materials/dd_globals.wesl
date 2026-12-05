// `globals(..)` (tests/dynamic_data.rs): the tint of the whole material is a global.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::globals::dd_wind::dd_wind;
import prism_generated::dd_globals;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dd_globals::params.tint.rgb * dd_wind.gain;
    s.roughness = 0.4 + dd_wind.strength * 0.5;
    return s;
}
