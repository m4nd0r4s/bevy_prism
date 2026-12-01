// prism_particles, sorted types and types with a per-camera kernel: after the per-slot append, one
// dispatch (a thread per key) that
//   - pads `keys[count..]` with the maximum key and `vals[count..]` with 0, so a sort over the
//     whole buffers leaves the live ones first (`settings.pad`);
//   - writes the indirect dispatch arguments of the gather: `ceil(count / workgroup)` workgroups
//     (at least one: the gather also zeroes the work cell), folded into Y above 65535;
//   - copies the work count to the final cell (`count[1]`, what the draw reads), and the drawn
//     count to the type's counters with `Emitter::with_stats`.
import prism_generated::particle_finish::{keys, vals, count, args, counters, settings};
import bevy_prism::dispatch::linear_index;

const T_ALIVE: u32 = 2u;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    let n = atomicLoad(&count[0]);
    if settings.pad != 0u && k >= n && k < arrayLength(&keys) {
        keys[k] = 0xffffffffu;
        vals[k] = 0u;
    }
    if k == 0u {
        let w = max((n + settings.workgroup - 1u) / settings.workgroup, 1u);
        var y = 1u;
        var x = w;
        if w > 65535u {
            y = (w + 65534u) / 65535u;
            x = (w + y - 1u) / y;
        }
        args[0] = x;
        args[1] = y;
        args[2] = 1u;
        atomicStore(&count[1], n);
        if settings.stats != 0u {
            atomicStore(&counters[T_ALIVE], n);
        }
    }
}
