// Dispatched indirectly: one workgroup (of 1 thread) per counted even value.
import prism_generated::indirect_fill::{out, tick};

@compute @workgroup_size(1)
fn main(@builtin(workgroup_id) wg: vec3<u32>) {
    if wg.x < arrayLength(&out) {
        out[wg.x] = tick.x;
    }
}
