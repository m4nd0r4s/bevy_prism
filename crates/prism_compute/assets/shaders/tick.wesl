// Conta execuções (thread 0) e lê `input`/`v` para que mudanças neles contem (RunOnChange).
import prism_generated::tick::{n, input, v};

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&n[0], 1u + 0u * (input[0] + v.x));
}
