// prism_particles: after the children consumed this type's collision events (its events phase),
// empties the hit buffer. One thread.
import prism_generated::particle_clear_hits::counters;

const T_HITS: u32 = 8u;

@compute @workgroup_size(1)
fn main() {
    atomicStore(&counters[T_HITS], 0u);
}
