// firefly_meadow example (FrameStart): zeroes the per-view counts (each slot's instance_count) and the
// counters of the culling kernel (stats[0], the wind echo, is rewritten every frame by it).
import prism_generated::reset_meadow::{counts, stats};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i < arrayLength(&counts) {
        atomicStore(&counts[i], 0u);
    }
    if i > 0u && i < arrayLength(&stats) {
        atomicStore(&stats[i], 0u);
    }
}
