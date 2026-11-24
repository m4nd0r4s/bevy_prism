// Opt-out da decisão D4: bindings declarados à mão, com o tipo errado (stride 8 ≠ 4 do Rust).
@group(0) @binding(0) var<storage, read> data: array<vec2<f32>>;
@group(0) @binding(1) var<storage, read_write> out: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = u32(data[id.x].x);
    }
}
