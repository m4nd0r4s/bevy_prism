// Kernel de teste do `gpu_error_attribution`: trivial; o erro vem do dispatch grande demais.
import prism_generated::boom_kernel::out;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = id.x;
    }
}
