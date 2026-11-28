// shading_models example: module of the `Cloth` material (model = Cloth). The surface() is the same in all five;
// only the lighting model changes.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_cloth;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_cloth::params.tint.rgb;
    s.roughness = shading_cloth::params.roughness;
    s.custom = shading_cloth::params.custom;
    return s;
}
