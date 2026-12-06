// Exported from materials/rock_graph.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::noise::fbm3;
import bevy_prism::uv::{triplanar_normal, triplanar_sample};
import prism_generated::rock_exported;

struct WetGradeOut {
    base: vec3<f32>,
    roughness: f32,
}

fn wet_grade(base: vec3<f32>, roughness: f32, wet: f32, moss: f32) -> WetGradeOut {
    var o: WetGradeOut;
    o.base = base * mix(1.0, mix(0.4, 0.75, moss), wet);
    o.roughness = mix(roughness, mix(0.1, 0.45, moss), wet);
    return o;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let mul = in.world_position * rock_exported::params.scale;
    let n_geo = in.world_normal;
    var albedo: vec3<f32>;
    var moss_map: vec3<f32>;
@if(TRIPLANAR) {
    let triplanar_sample_2 = triplanar_sample(rock_exported::albedo, rock_exported::albedo_sampler, mul, n_geo, 4.0);
    albedo = triplanar_sample_2.rgb;
    let triplanar_sample_3 = triplanar_sample(rock_exported::moss_tex, rock_exported::moss_tex_sampler, mul * 2.3, n_geo, 2.0);
    moss_map = triplanar_sample_3.rgb;
}
    let uv_scaled = in.uv * rock_exported::params.scale;
@if(!TRIPLANAR) {
    let sample = textureSample(rock_exported::albedo, rock_exported::albedo_sampler, uv_scaled);
    albedo = sample.rgb;
    let sample_2 = textureSample(rock_exported::moss_tex, rock_exported::moss_tex_sampler, uv_scaled * 2.3);
    moss_map = sample_2.rgb;
}
    let tinted = albedo * rock_exported::params.tint.rgb;
    var n: vec3<f32>;
@if(HAS_NORMAL) {
    var detail: vec3<f32>;
    @if(!TRIPLANAR) {
        let sample_3 = textureSample(rock_exported::normal, rock_exported::normal_sampler, uv_scaled);
        let t = sample_3.xyz * 2.0 - 1.0;
        detail = normalize(n_geo * t.z + vec3<f32>(1.0, 0.0, 0.0) * t.x + vec3<f32>(0.0, 0.0, 1.0) * t.y);
    }
    @if(TRIPLANAR) {
        detail = triplanar_normal(rock_exported::normal, rock_exported::normal_sampler, mul, n_geo, 4.0);
    }
    n = detail;
}
@if(!HAS_NORMAL) {
    n = n_geo;
}
    let up = dot(n, vec3<f32>(0.0, 1.0, 0.0));
    let breakup = fbm3(in.world_position * 1.9, 4, 2.0, 0.5);
    let cavity = in.color.r;
    var base: vec3<f32>;
    var roughness: f32;
    var moss: f32;
    var n_final: vec3<f32>;
@if(MOSSY) {
    let grow = up * 0.85 + breakup * 0.55 + (1.0 - cavity) * 0.45 - 0.2;
    let grown = smoothstep(0.35, 0.7, grow) * rock_exported::params.moss_amount;
    base = mix(tinted, moss_map * rock_exported::params.moss_tint.rgb, grown);
    roughness = mix(0.82, 0.95, grown);
    moss = grown;
    n_final = normalize(mix(n, n_geo, grown * 0.7));
}
@if(!MOSSY) {
    base = tinted;
    roughness = 0.82;
    moss = 0.0;
    n_final = n;
}
    let wet = clamp(rock_exported::instance_at(in.tag).wetness, 0.0, 1.0);
    let wet_grade_2 = wet_grade(base, roughness, wet, moss);
    s.base_color = wet_grade_2.base;
    s.roughness = wet_grade_2.roughness;
    s.reflectance = mix(0.5, 0.6, wet);
    s.normal = n_final;
    s.occlusion = mix(0.35, 1.0, cavity);
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
