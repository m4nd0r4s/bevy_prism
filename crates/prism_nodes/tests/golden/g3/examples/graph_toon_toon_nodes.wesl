// Generated from materials/graph_toon/toon_nodes.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_nodes;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_nodes::params.tint.rgb;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let toon_steps_2 = toon_steps(dot(l.N, l.L), toon_nodes::params.bands, toon_nodes::params.softness);
    return s.base_color * (toon_steps_2 * step(0.5, l.shadow)) * l.radiance / 3.1415927;
}
