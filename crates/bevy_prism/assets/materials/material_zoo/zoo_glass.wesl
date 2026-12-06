// Exported from materials/material_zoo/glass.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::scene::{color, main_light_direction, screen_uv, world_to_view_dir};
import prism_generated::zoo_glass;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let screen_uv_2 = screen_uv(in.frag_coord);
    let view_dir = in.view_dir;
    let thickness = 1.0 - saturate(dot(in.world_normal, view_dir));
    let mul = world_to_view_dir(in.world_normal).xy * (fma(thickness, 1.2, 0.35) * zoo_glass::params.strength);
    let color_2 = color(screen_uv_2 - mul * fma(zoo_glass::params.dispersion, -1.0, 1.0));
    let color_3 = color(screen_uv_2 - mul);
    let color_4 = color(screen_uv_2 - mul * fma(zoo_glass::params.dispersion, 1.0, 1.0));
    let refracted = vec3<f32>(color_2.x, color_3.y, color_4.z);
    let reflect_2 = reflect(-view_dir, in.world_normal);
    let main_light_direction_2 = main_light_direction();
    let glint = pow(saturate(dot(reflect_2, main_light_direction_2)), zoo_glass::params.gloss) * vec3<f32>(6.0, 5.6, 5.0);
    s.base_color = refracted * mix(vec3<f32>(1.0, 1.0, 1.0), zoo_glass::params.tint.rgb, thickness) + mix(vec3<f32>(0.1, 0.12, 0.18), zoo_glass::params.sky.rgb, saturate(fma(reflect_2.y, 0.5, 0.5))) * fma(pow(1.0 - saturate(dot(in.world_normal, view_dir)), 4.0), 1.0, 0.16) + glint;
    return s;
}
