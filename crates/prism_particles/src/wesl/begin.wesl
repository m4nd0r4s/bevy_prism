// prism_particles: start of an effect's frame (one thread). What the previous frame's `update` left in
// the `dead` list becomes what this frame's spawns may occupy, starting after what the events
// (sub-emitter) already used; zeroes the frame counters.
import prism_generated::particle_begin::counters;

@compute @workgroup_size(1)
fn main() {
    let dead_n = atomicLoad(&counters[0]);
    let used = min(atomicLoad(&counters[4]), dead_n);
    atomicStore(&counters[1], dead_n);   // AVAIL
    atomicStore(&counters[2], used);     // CURSOR (spawns start after the events)
    atomicStore(&counters[0], 0u);       // DEAD (update rebuilds it)
    atomicStore(&counters[3], 0u);       // EVENTS
    atomicStore(&counters[4], 0u);       // EVENT_CURSOR
    atomicStore(&counters[5], 0u);       // TUNNEL
    atomicStore(&counters[7], 0u);       // INVERSIONS
}
