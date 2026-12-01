// prism_particles: start of a type's frame, one thread per counter row (row 0 is the type's, row
// `1 + r` the instance of table row `r`). Zeroes what the frame accumulates. The free list of an
// instance (`DEAD`) is rebuilt by this frame's update, so it restarts at zero, except for an
// instance that is not simulated this frame (`SKIP`): its list and cursor stay as they were. Thread 0
// also zeroes the draw's counts (`count[0]`, what the build and the per-camera kernels append to).
import prism_generated::particle_begin::{counters, count, instances, settings};

const CS: u32 = 16u;
const T_EVENTS: u32 = 0u;
const T_TUNNEL: u32 = 1u;
const T_INVERSIONS: u32 = 3u;
const T_PARENT_EVENTS: u32 = 7u;
const I_DEAD: u32 = 0u;
const I_CURSOR: u32 = 1u;
const F_ACTIVE: u32 = 1u;
const F_SKIP: u32 = 4u;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let r = gid.x;
    if r > settings.n_rows {
        return;
    }
    let base = r * CS;
    if r == 0u {
        atomicStore(&counters[T_EVENTS], 0u);
        atomicStore(&counters[T_INVERSIONS], 0u);
        atomicStore(&counters[T_TUNNEL], 0u);
        atomicStore(&counters[T_PARENT_EVENTS], 0u);
        atomicStore(&count[0], 0u);
        return;
    }
    let f = instances[r - 1u].flags;
    if (f & F_ACTIVE) == 0u || (f & F_SKIP) != 0u {
        return;
    }
    atomicStore(&counters[base + I_CURSOR], 0u);
    atomicStore(&counters[base + I_DEAD], 0u);
}
