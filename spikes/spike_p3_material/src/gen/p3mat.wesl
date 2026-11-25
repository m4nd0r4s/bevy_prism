// prism_generated::p3mat — o que o derive(SurfaceMaterial) geraria.
struct P3Params {
    base: vec4<f32>,
}
struct P3Instance {
    color: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: P3Params;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> instances: array<P3Instance>;

fn instance(tag: u32) -> P3Instance {
    return instances[tag];
}

// IO do template: os campos do Bevy nas mesmas locations + os varyings do usuário
// achatados a partir da location 10 (gerado a partir da reflection do struct Varyings).
struct PrismVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(6) @interpolate(flat) instance_index: u32,
    @location(10) v_wave: f32,
    @location(11) v_tint: vec3<f32>,
}
