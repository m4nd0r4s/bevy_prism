// Generated from materials/toon_chain.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_chain;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_chain::params.tint.rgb;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let toon_steps_2 = toon_steps(dot(l.N, l.L), toon_chain::params.bands, 0.08);
    let diffuse = s.base_color * (toon_steps_2 * step(0.5, l.shadow));
    return diffuse * l.radiance;
}
