// Copia as instâncias para a lista do slot desta view (tests/surface_instances.rs, v0.3.2):
// `dst[slot * CAP + i] = src[i]` e `counts[slot] = len(src)`. Com `RunInShadowViews`, roda
// também nas cascatas e nas faces de sombra.
import prism_generated::fill_slots::{src_p, src_c, dst_p, dst_c, counts, info};

const CAP: u32 = 8u;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let n = arrayLength(&src_p);
    if i >= n { return; }
    let base = info.slot * CAP;
    if base + i >= arrayLength(&dst_p) || info.slot >= arrayLength(&counts) { return; }
    dst_p[base + i] = src_p[i];
    dst_c[base + i] = src_c[i];
    if i == 0u {
        atomicStore(&counts[info.slot], n);
    }
}
