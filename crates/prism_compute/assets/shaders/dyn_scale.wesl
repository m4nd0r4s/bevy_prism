// Dynamic kernel (ComputeJob): the shader declares its own bindings; Rust binds them by name.
struct Params {
    factor: f32,
    offset: f32,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<storage, read> input: array<f32>;
@group(0) @binding(1) var<storage, read_write> output: array<f32>;
@group(0) @binding(2) var<uniform> params: Params;

override WG: u32 = 32;

@compute @workgroup_size(WG)
fn scale(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&input) {
        output[id.x] = input[id.x] * params.factor + params.offset;
    }
}

// Another entry point in the same file (`dyn_scale.wesl#negate`).
@compute @workgroup_size(64)
fn negate(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&input) {
        output[id.x] = -input[id.x] + 0.0 * params.factor;
    }
}
