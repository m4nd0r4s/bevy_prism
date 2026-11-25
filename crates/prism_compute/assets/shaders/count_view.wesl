// Conta execuções de um kernel `#[view]` (uma por câmera; prism-aov.37).
import prism_generated::count_view::{counter, view};

@compute @workgroup_size(1)
fn main() {
    if view.viewport.z > 0.0 {
        atomicAdd(&counter[0], 1u);
    }
}
