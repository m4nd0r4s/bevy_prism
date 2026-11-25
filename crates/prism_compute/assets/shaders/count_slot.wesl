// Conta execuções por estágio: `counter[slot.x] += 1` (prism-aov.37).
import prism_generated::count_slot::{counter, slot};

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&counter[slot.x], 1u);
}
