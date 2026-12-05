// Generated from materials/wet_stone.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::wet_stone;

struct WetGradeOut {
    base: vec3<f32>,
    roughness: f32,
}

fn wet_grade(base: vec3<f32>, roughness: f32, wet: f32, moss: f32, mask: texture_2d<f32>, mask_sampler: sampler, uv: vec2<f32>) -> WetGradeOut {
    var o: WetGradeOut;
    let darken = mix(1.0, mix(0.4, 0.75, moss), wet);
    let sample = textureSample(mask, mask_sampler, uv);
    var prism_forward: f32;
@if(PRISM_FORWARD) {
    prism_forward = mix(roughness, mix(0.1, 0.45, moss), wet);
}
@if(!PRISM_FORWARD) {
    prism_forward = roughness;
}
    o.base = base * (darken * sample.r);
    o.roughness = prism_forward;
    return o;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let wet_grade_2 = wet_grade(wet_stone::params.tint.rgb, 0.8, wet_stone::params.wetness, wet_stone::params.moss, wet_stone::mask, wet_stone::mask_sampler, in.uv);
    let wet_grade_3 = wet_grade(vec3<f32>(0.2, 0.3, 0.1), wet_grade_2.roughness, 1.0, wet_stone::params.moss, wet_stone::mask, wet_stone::mask_sampler, in.uv);
    s.base_color = wet_grade_2.base;
    s.roughness = wet_grade_3.roughness;
    s.emissive = wet_grade_3.base;
    return s;
}
