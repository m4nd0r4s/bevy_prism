// Exemplo grass (FrameStart): zera as contagens por view (instance_count de cada slot) e os
// contadores da auditoria.
import prism_generated::cull_reset::{counts, stats};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i < arrayLength(&counts) {
        atomicStore(&counts[i], 0u);
    }
    // stats[0] é o eco do vento (escrito pelo culling).
    if i > 0u && i < arrayLength(&stats) {
        atomicStore(&stats[i], 0u);
    }
}
