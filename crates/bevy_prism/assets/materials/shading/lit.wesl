// shading_models example: module of the `Lit` material (model = Lit). The surface() is the same in all five;
// only the lighting model changes.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_lit;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_lit::params.tint.rgb;
    s.roughness = shading_lit::params.roughness;
    s.custom = shading_lit::params.custom;
    return s;
}
