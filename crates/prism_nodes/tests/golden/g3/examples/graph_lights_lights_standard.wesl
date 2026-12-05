// Generated from materials/graph_lights/lights/standard.pgraph (light@1). Edit the graph, not this file.
import bevy_prism::surface::{Surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{standard, standard_ambient};

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return standard(l, s);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s);
}
