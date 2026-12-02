// prism_particles neighbours grid, step 4: the scanned cell starts become the scatter cursors and
// are published to the simulation, which reads them from the free-list buffer.
import prism_generated::particle_grid_prep::{starts, cursor, dead, settings};
import bevy_prism::dispatch::linear_index;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = linear_index(gid, nwg, 256u);
    if i <= settings.cells {
        let s = starts[i];
        atomicStore(&cursor[i], s);
        dead[settings.starts + i] = s;
    }
}
