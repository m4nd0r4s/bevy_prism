// Generated from materials/routed.pgraph (surface@1, light@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput};
import prism_generated::routed;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.custom = vec4<f32>(vec3<f32>(in.uv, 0.0), 0.0);
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return l.radiance * fract(s.custom.xy * 4.0).x;
}
