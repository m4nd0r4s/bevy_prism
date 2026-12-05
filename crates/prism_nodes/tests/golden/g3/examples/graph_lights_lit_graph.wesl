// Generated from materials/graph_lights/lit_graph.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{standard, standard_ambient};
import prism_generated::lit_graph;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = lit_graph::params.tint.rgb;
    s.roughness = lit_graph::params.roughness;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return standard(l, s);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s);
}
