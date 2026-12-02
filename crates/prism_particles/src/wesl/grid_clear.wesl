// prism_particles neighbours grid, step 1: zeroes the `cells + 1` counts.
import prism_generated::particle_grid_clear::{counts, settings};
import bevy_prism::dispatch::linear_index;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = linear_index(gid, nwg, 256u);
    if i <= settings.cells {
        atomicStore(&counts[i], 0u);
    }
}
