// Exported from materials/material_zoo/hologram.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, VertexInput, VertexOut, default_vertex, local_to_world, local_to_world_normal};
import bevy_prism::random::hash21;
import prism_generated::zoo_hologram;

fn vertex(in: VertexInput) -> VertexOut {
    var o = default_vertex(in);
    let world_position = local_to_world(in, in.local_position);
    let hash21_2 = hash21(vec2<f32>(floor(world_position.y * 22.0), floor(in.time * 7.0)));
    o.world_position = world_position + vec3<f32>(step(0.93, hash21_2) * zoo_hologram::params.glitch, 0.0, 0.0);
    o.world_normal = normalize(local_to_world_normal(in, in.local_normal));
    return o;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let value = pow(1.0 - saturate(dot(in.world_normal, in.view_dir)), zoo_hologram::params.rim_power);
    let swizzle = in.world_position.y;
    let time = in.time;
    let scanline = 1.0 - smoothstep(0.0, 0.42, fract(swizzle * zoo_hologram::params.scan_density - time * zoo_hologram::params.scroll));
    let sweep = pow(1.0 - fract(swizzle * 0.55 - time * 0.28), 7.0);
    let hash21_2 = hash21(vec2<f32>(floor(time * 11.0), 3.1));
    let flicker = fma(sin(time * 43.0) * sin(time * 7.3), 0.1, 0.9) * mix(1.0, 0.5, step(0.88, hash21_2));
    let hdr = mix(zoo_hologram::params.tint.rgb, vec3<f32>(1.0, 1.0, 1.0), saturate(fma(value, 2.0, -0.9))) * ((value * 1.5 + fma(scanline, 0.7, 0.3) * 0.55 + sweep * 1.1 + 0.12) * flicker) * zoo_hologram::params.intensity;
    s.base_color = hdr;
    return s;
}
