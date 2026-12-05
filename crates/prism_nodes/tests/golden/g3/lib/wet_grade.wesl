// Generated from materials/lib/wet_grade.pgraph (subgraph@1). Edit the graph, not this file.

struct WetGrade2Out {
    base: vec3<f32>,
    roughness: f32,
}

fn wet_grade_2(base: vec3<f32>, roughness: f32, wet: f32, moss: f32, mask: texture_2d<f32>, mask_sampler: sampler, uv: vec2<f32>) -> WetGrade2Out {
    var o: WetGrade2Out;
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
