// Conta execuções de um kernel `#[view(info)]` por tipo de view (v0.3.2, prism-aov.41):
// counter[kind] += 1 e marca o slot visto em seen[slot] = kind + 1.
import prism_generated::count_kinds::{counter, seen, info};

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&counter[info.kind], 1u);
    if info.slot < arrayLength(&seen) {
        atomicStore(&seen[info.slot], info.kind + 1u);
    }
}
