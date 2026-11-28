// Test kernel for `gpu_error_attribution`: trivial; the error comes from the oversized dispatch.
import prism_generated::boom_kernel::out;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = id.x;
    }
}
