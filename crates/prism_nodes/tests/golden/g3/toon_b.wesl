// Generated from materials/toon_b.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_b;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = mix(toon_b::params.tint.rgb, vec3<f32>(1.0, 1.0, 1.0), step(0.5, fract(in.uv.x * toon_b::params.stripes)));
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let toon_steps_2 = toon_steps(dot(l.N, l.L), toon_b::params.bands, toon_b::params.softness);
    return s.base_color * (toon_steps_2 * step(0.5, l.shadow)) * l.radiance;
}
