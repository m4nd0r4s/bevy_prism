// prism_vfx (ParticleEffect::with_stats): inversões na ordem das chaves desenhadas e a contagem
// de vivas copiada nos contadores (um só espelho para a CPU, do mesmo frame).
import prism_generated::vfx_stats::{keys, count, counters};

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
