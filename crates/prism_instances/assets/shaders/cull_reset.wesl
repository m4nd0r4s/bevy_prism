// Resets the instance_count of the draw args to zero (DrawIndexedIndirectArgs layout as u32).
import prism_generated::cull_reset::args;

@compute @workgroup_size(1)
fn main() {
    atomicStore(&args[1], 0u);
}
