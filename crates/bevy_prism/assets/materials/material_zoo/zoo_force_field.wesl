// Exported from materials/material_zoo/force_field.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::{value3, worley3};
import bevy_prism::scene::{depth_linear, fragment_depth_linear};
import prism_generated::zoo_force_field;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let depth_linear_2 = depth_linear(in.frag_coord);
    let fragment_depth_linear_2 = fragment_depth_linear(in.frag_coord);
    let gap = max(depth_linear_2 - fragment_depth_linear_2, 0.0);
    let intersection = pow(1.0 - saturate(gap / zoo_force_field::params.edge_width), 2.5);
    let mul = in.world_normal * zoo_force_field::params.cells;
    let worley3_2 = worley3(mul);
    let cell_edge = 1.0 - smoothstep(0.0, 0.1, worley3_2.y - worley3_2.x);
    let time = in.time;
    let value3_2 = value3(mul * 0.8 + vec3<f32>(0.0, time * 0.4, 0.0));
    let pulse = pow(1.0 - fract(in.world_position.y * 0.5 - time * zoo_force_field::params.pulse_speed), 9.0);
    let hdr = mix(zoo_force_field::params.tint.rgb, vec3<f32>(1.0, 1.0, 1.0), saturate(fma(intersection, 1.4, -0.3))) * (cell_edge * (fma(fma(value3_2, 0.5, 0.5), 0.65, 0.25) + pulse * 1.6) + pow(1.0 - saturate(dot(in.world_normal, in.view_dir)), 2.0) * 0.55 + intersection * 2.6 + 0.03) * zoo_force_field::params.intensity;
    s.base_color = hdr;
    return s;
}
