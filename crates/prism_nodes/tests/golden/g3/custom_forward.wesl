// Generated from materials/custom_forward.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import prism_generated::custom_forward;
import package::materials::toon_light;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = custom_forward::params.tint.rgb;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return toon_light::light(l, s);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return toon_light::ambient(a, s);
}
