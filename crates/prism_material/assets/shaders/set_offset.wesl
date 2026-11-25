// Kernel de teste (tests/surface_graph.rs): escreve `value` em out[0].
import prism_generated::set_offset::{out, value};

@compute @workgroup_size(1)
fn main() {
    out[0] = value;
}
