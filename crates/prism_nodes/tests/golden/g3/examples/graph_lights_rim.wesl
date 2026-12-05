// Generated from materials/graph_lights/rim.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{standard, standard_ambient};
import prism_generated::rim;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = rim::params.tint.rgb;
    s.roughness = rim::params.roughness;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let standard_2 = standard(l, s);
    return standard_2 + rim::params.rim_color.rgb * rim::params.rim_strength * (pow(1.0 - saturate(dot(l.N, l.V)), rim::params.rim_power) * saturate(dot(l.N, l.L))) * l.radiance * l.shadow;
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s);
}
