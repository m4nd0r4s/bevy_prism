// Exported from materials/graph_toon/lights/toon.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{Surface};
import bevy_prism::light::{LightInput};
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_light;

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let toon_steps_2 = toon_steps(dot(l.N, l.L), toon_light::params.bands, toon_light::params.softness);
    return s.base_color * (toon_steps_2 * step(0.5, l.shadow)) * l.radiance / 3.1415927;
}
