// Appends `tag.x` to a log: log[0] = counter, log[1..] = tags in execution order.
import prism_generated::append::{log, tag};

@compute @workgroup_size(1)
fn main() {
    let i = atomicAdd(&log[0], 1u);
    if i + 1u < arrayLength(&log) {
        atomicStore(&log[i + 1u], tag.x);
    }
}
