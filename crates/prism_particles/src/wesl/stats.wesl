// prism_particles (ParticleEffect::with_stats): inversions in the order of the drawn keys and the live
// count copied into the counters (a single CPU mirror, from the same frame).
import prism_generated::particle_stats::{keys, count, counters};

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    let n = min(count[0], arrayLength(&keys));
    if k == 0u {
        atomicStore(&counters[6], n);
    }
    if k + 1u < n && keys[k] > keys[k + 1u] {
        atomicAdd(&counters[7], 1u);
    }
}
