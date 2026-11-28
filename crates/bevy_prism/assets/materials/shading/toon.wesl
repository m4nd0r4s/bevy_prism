// shading_models example: module of the `Toon` material (model = Toon). The surface() is the same in all five;
// only the lighting model changes.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_toon;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_toon::params.tint.rgb;
    s.roughness = shading_toon::params.roughness;
    s.custom = shading_toon::params.custom;
    return s;
}
