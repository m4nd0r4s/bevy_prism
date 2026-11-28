// User module for `Pebble` (a single param): the "small" layout from spike P4a.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::pebble;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = pebble::params.tint.rgb;
    s.metallic = 0.2;
    s.roughness = 0.35;
    return s;
}
