// prism_particles, `Bounds::Gpu`: start of the frame's measurement, one thread per instance row. A row
// of `bounds` is 8 words: the box's minimum (3, as ordered integers: see `bounds_reduce.wesl`), its
// maximum (3), the top speed (as the float's bits, which order like integers when not negative) and
// the number of live particles. "Empty" is the minimum above everything and the maximum below it.
import prism_generated::particle_bounds_clear::{bounds, settings};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let r = gid.x;
    if r >= settings.n_rows {
        return;
    }
    let b = r * 8u;
    for (var k = 0u; k < 3u; k++) {
        atomicStore(&bounds[b + k], 0xffffffffu);
        atomicStore(&bounds[b + 3u + k], 0u);
    }
    atomicStore(&bounds[b + 6u], 0u);
    atomicStore(&bounds[b + 7u], 0u);
}
