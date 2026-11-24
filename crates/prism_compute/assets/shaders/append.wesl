// Acrescenta `tag.x` a um log: log[0] = contador, log[1..] = tags na ordem de execução.
import prism_generated::append::{log, tag};

@compute @workgroup_size(1)
fn main() {
    let i = atomicAdd(&log[0], 1u);
    if i + 1u < arrayLength(&log) {
        atomicStore(&log[i + 1u], tag.x);
    }
}
