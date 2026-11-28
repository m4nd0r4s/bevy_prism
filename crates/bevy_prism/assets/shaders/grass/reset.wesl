// grass example (FrameStart): zeroes the per-view counts (each slot's instance_count) and the
// audit counters.
import prism_generated::cull_reset::{counts, stats};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i < arrayLength(&counts) {
        atomicStore(&counts[i], 0u);
    }
    // stats[0] is the wind echo (written by the culling).
    if i > 0u && i < arrayLength(&stats) {
        atomicStore(&stats[i], 0u);
    }
}
