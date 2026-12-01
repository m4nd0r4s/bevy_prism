// prism_particles (Emitter::with_stats): the drawn count (the Compact count) copied into the type's
// counters, so one CPU mirror reads it from the same frame as everything else. One thread.
import prism_generated::particle_alive::{count, counters};

const T_ALIVE: u32 = 2u;

@compute @workgroup_size(1)
fn main() {
    atomicStore(&counters[T_ALIVE], count[0]);
}
