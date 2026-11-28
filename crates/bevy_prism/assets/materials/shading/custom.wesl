// shading_models example: module of the `Custom` material (model = Custom). The surface() is the same in all five;
// only the lighting model changes.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::LightInput;
import bevy_prism::light_std::{half_lambert, specular_ggx};
import prism_generated::shading_custom;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_custom::params.tint.rgb;
    s.roughness = shading_custom::params.roughness;
    s.custom = shading_custom::params.custom;
    return s;
}

// Custom lighting (model = Custom): half-Lambert (the back side doesn't go black) + the
// StandardMaterial specular; without ambient(), the indirect term is light_std::standard_ambient.
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return half_lambert(l, s) + specular_ggx(l, s);
}
