// Counts runs (thread 0) and reads `input`/`v` so that changes to them count (RunOnChange).
import prism_generated::tick::{n, input, v};

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&n[0], 1u + 0u * (input[0] + v.x));
}
