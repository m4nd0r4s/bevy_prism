// Recovery: kernel trivial disparado com 1 000 000 de workgroups (> 65535) → erro de validação.
import prism_generated::rec_bad::sink;

@compute @workgroup_size(1)
fn main() {
    sink[0] = 1u;
}
