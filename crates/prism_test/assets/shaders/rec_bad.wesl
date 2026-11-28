// Recovery: trivial kernel dispatched with 1,000,000 workgroups (> 65535) → validation error.
import prism_generated::rec_bad::sink;

@compute @workgroup_size(1)
fn main() {
    sink[0] = 1u;
}
