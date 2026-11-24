// Spike F: out[i] = frame + i ; também escreve frame em startup_buf[0] e lazy_buf[0].
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@group(0) @binding(1) var<uniform> frame: vec4<u32>;

@compute @workgroup_size(64)
fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = frame.x + id.x;
    }
}
