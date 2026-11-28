// Counts the even values of `input` into args[0] (workgroups of the indirect dispatch).
import prism_generated::args_count::{input, args};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&input) && input[id.x] % 2u == 0u {
        atomicAdd(&args[0], 1u);
    }
}
