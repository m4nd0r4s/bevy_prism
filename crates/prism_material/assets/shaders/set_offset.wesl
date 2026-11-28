// Test kernel (tests/surface_graph.rs): writes `value` to out[0].
import prism_generated::set_offset::{out, value};

@compute @workgroup_size(1)
fn main() {
    out[0] = value;
}
