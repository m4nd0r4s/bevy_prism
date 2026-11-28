// Counts runs of a `#[view(info)]` kernel per view kind (v0.3.2, prism-aov.41):
// counter[kind] += 1 and marks the seen slot with seen[slot] = kind + 1.
import prism_generated::count_kinds::{counter, seen, info};

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&counter[info.kind], 1u);
    if info.slot < arrayLength(&seen) {
        atomicStore(&seen[info.slot], info.kind + 1u);
    }
}
