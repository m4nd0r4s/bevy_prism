// 1D dispatch with more than 65535 workgroups (folded into Y): counts the valid threads.
import prism_generated::fold_count::{counter, n};
import bevy_prism::dispatch::linear_index;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = linear_index(id, nwg, 64u);
    if i < n.x {
        atomicAdd(&counter[0], 1u);
    }
}
