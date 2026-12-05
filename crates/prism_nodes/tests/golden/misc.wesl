// Generated from materials/misc.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::worley2;
import prism_generated::misc;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let mul = in.world_position * 1.9;
    let combine = vec3<f32>(in.uv.xx.x, misc::params.offset.y, in.time);
    let split = in.world_position;
    let mix_2 = (mul + mul) * select(vec3<f32>(vec3<i32>(combine)), combine, split.x + split.z > 0.0);
    let target_2 = normalize(mix_2);
    let worley2_2 = worley2(in.uv);
    let add = 2.0 - (misc::params.gain - 0.25) + (misc::params.gain + in.time);
    s.base_color = target_2;
    s.alpha = f32(misc::params.steps);
    s.metallic = (worley2_2.x + worley2_2.y) * misc::params.gain + 0.5;
    s.roughness = saturate(length(mix(cross(clamp(in.world_normal, vec3<f32>(-1.0), vec3<f32>(f32(misc::params.steps) * 0.25)), misc::params.tint.xyz), in.world_normal, -add * add / 3.0)));
    s.emissive = textureSampleLevel(misc::albedo, misc::albedo_sampler, in.uv, 2.0).xyz;
    return s;
}
