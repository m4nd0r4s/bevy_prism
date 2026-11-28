// Opt-out of decision D4: hand-declared bindings with the wrong type (stride 8 ≠ Rust's 4).
@group(0) @binding(0) var<storage, read> data: array<vec2<f32>>;
@group(0) @binding(1) var<storage, read_write> out: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = u32(data[id.x].x);
    }
}
