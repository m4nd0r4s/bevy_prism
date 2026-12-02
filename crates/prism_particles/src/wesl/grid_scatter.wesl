// prism_particles neighbours grid, step 5: every live particle of a running instance takes the
// next place of its cell and writes its position, slot and velocity there. `update()` reads this
// snapshot, so every particle sees the same neighbours whatever the order of the threads.
import prism_generated::particle_grid_scatter::{particles, instances, cursor, dead, settings};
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
        let k = atomicAdd(&cursor[c], 1u);
        let o = settings.items + k * 8u;
        dead[o] = bitcast<u32>(p.pos.x);
        dead[o + 1u] = bitcast<u32>(p.pos.y);
        dead[o + 2u] = bitcast<u32>(p.pos.z);
        dead[o + 3u] = i;
        dead[o + 4u] = bitcast<u32>(p.vel.x);
        dead[o + 5u] = bitcast<u32>(p.vel.y);
        dead[o + 6u] = bitcast<u32>(p.vel.z);
        dead[o + 7u] = 0u;
    }
}
