// prism_particles (sub-emitters): one thread. Copies the parent's event count (deaths or collisions, clamped to
// the parent's event buffer) into this type's counters, where the events phase reads it, and
// writes the indirect dispatch arguments for one thread per event.
import prism_generated::particle_event_args::{counters, parent_counters, args, settings};

const T_PARENT_EVENTS: u32 = 7u;

@compute @workgroup_size(1)
fn main() {
    let n = min(parent_counters[settings.count_index], settings.capacity);
    atomicStore(&counters[T_PARENT_EVENTS], n);
    args[0] = (n + 255u) / 256u;
    args[1] = 1u;
    args[2] = 1u;
}
