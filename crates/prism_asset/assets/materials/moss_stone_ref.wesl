// The hand-written twin of `moss_stone.pgraph` (the canary of the shader graph, prism-c9z.1): the
// same expressions in the style of `rock.wesl` (`var`, `*=`, its own order of statements), under the
// module `moss_stone_ref`. The graph material has to draw exactly what this draws.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import bevy_prism::noise::fbm3;
import prism_generated::moss_stone_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var base: vec3<f32>;
@if(TRIPLANAR) {
    base = triplanar_sample(moss_stone_ref::albedo, moss_stone_ref::albedo_sampler, in.world_position * moss_stone_ref::params.scale, in.world_normal, 4.0).rgb;
}
@if(!TRIPLANAR) {
    base = textureSample(moss_stone_ref::albedo, moss_stone_ref::albedo_sampler, in.uv * moss_stone_ref::params.scale).rgb;
}
    base *= moss_stone_ref::params.tint.rgb;
    let breakup = fbm3(in.world_position * 1.9, 4, 2.0, 0.5);
    let up = dot(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let moss = smoothstep(0.35, 0.7, up * 0.85 + breakup * 0.55 - 0.2) * moss_stone_ref::params.moss_amount;
    s.base_color = mix(base, moss_stone_ref::params.moss_tint.rgb, moss);
    s.roughness = mix(0.82, 0.95, moss);
    return s;
}
