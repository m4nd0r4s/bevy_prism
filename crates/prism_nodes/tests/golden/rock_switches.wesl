// Generated from materials/rock_switches.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::noise::fbm3;
import bevy_prism::uv::{triplanar_normal, triplanar_sample};
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var base: vec3<f32>;
    var moss_v: f32;
    var n: vec3<f32>;
@if(TRIPLANAR) {
    let mul = in.world_position * rock::params.scale;
    let triplanar_sample_2 = triplanar_sample(rock::albedo, rock::albedo_sampler, mul, in.world_normal, 4.0);
    base = triplanar_sample_2.rgb;
    var has_normal: vec3<f32>;
    @if(HAS_NORMAL) {
        has_normal = triplanar_normal(rock::normal, rock::normal_sampler, mul, in.world_normal, 4.0);
    }
    @if(!HAS_NORMAL) {
        has_normal = in.world_normal;
    }
    n = has_normal;
}
@if(!TRIPLANAR) {
    let sample = textureSample(rock::albedo, rock::albedo_sampler, in.uv * rock::params.scale);
    base = sample.rgb;
    n = in.world_normal;
}
@if(MOSSY) {
    let breakup = fbm3(in.world_position, 4, 2.0, 0.5);
    moss_v = smoothstep(0.35, 0.7, dot(in.world_normal, vec3<f32>(0.0, 1.0, 0.0)) + breakup) * rock::params.moss_amount;
}
@if(!MOSSY) {
    moss_v = 0.0;
}
    s.base_color = mix(base * rock::params.tint.rgb, vec3<f32>(0.2, 0.45, 0.15), moss_v);
    s.roughness = mix(0.82, 0.95, moss_v);
    s.normal = n;
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
