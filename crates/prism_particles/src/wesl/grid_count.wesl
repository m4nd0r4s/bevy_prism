// prism_particles neighbours grid, step 2: every live particle of a running instance counts itself
// into its cell.
import prism_generated::particle_grid_count::{particles, instances, counts, settings};
import bevy_prism::particles::grid::{cell_coord_in, cell_index};
import bevy_prism::dispatch::linear_index;

const F_ACTIVE: u32 = 1u;
const F_RESET: u32 = 2u;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = linear_index(gid, nwg, 256u);
    if i >= settings.n_slots {
        return;
    }
    let f = instances[i / settings.stride].flags;
    if (f & (F_ACTIVE | F_RESET)) != F_ACTIVE {
        return;
    }
    let p = particles[i];
    if p.life > 0.0 {
        let c = cell_index(cell_coord_in(p.pos, settings.cell, settings.plane), settings.dim);
        atomicAdd(&counts[c], 1u);
    }
}
