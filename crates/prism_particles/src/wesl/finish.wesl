// prism_particles, sorted types and types with a per-camera kernel: after the per-slot append, one
// thread that
//   - writes the indirect dispatch arguments of the gather (and of the ribbons' rekey):
//     `ceil(count / workgroup)` workgroups (at least one: the gather also zeroes the work cell),
//     folded into Y above 65535;
//   - copies the work count to the final cell (`count[1]`, what the draw reads), and the drawn
//     count to the type's counters with `Emitter::with_stats`.
// The sort that follows is sized from the count too (`RadixSort::count`), so nothing pads the keys
// past it and nothing runs over the arena's whole budget.
import prism_generated::particle_finish::{count, args, counters, settings};

const T_ALIVE: u32 = 2u;

@compute @workgroup_size(1)
fn main() {
    let n = atomicLoad(&count[0]);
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
