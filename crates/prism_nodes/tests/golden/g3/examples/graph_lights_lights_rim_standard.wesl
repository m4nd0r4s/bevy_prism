// Generated from materials/graph_lights/lights/rim_standard.pgraph (light@1). Edit the graph, not this file.
import bevy_prism::surface::{Surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{standard, standard_ambient};
import prism_generated::rim_light;

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let standard_2 = standard(l, s);
    return standard_2 + rim_light::params.rim_color.rgb * rim_light::params.rim_strength * (pow(1.0 - saturate(dot(l.N, l.V)), rim_light::params.rim_power) * saturate(dot(l.N, l.L))) * l.radiance * l.shadow;
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s);
}
