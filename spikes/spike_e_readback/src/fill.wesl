// Spike E: escreve data[i] = frame + i em 1M de u32 a cada frame.
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@group(0) @binding(1) var<uniform> frame: vec4<u32>;

@compute @workgroup_size(256)
fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&data) {
        data[id.x] = frame.x + id.x;
    }
}
