// prism_particles neighbours grid, optional step 6 (`Emitter::ordered_neighbors`): one thread per cell sorts its
// items by their state, position then velocity compared component by component (an insertion sort: a cell
// holds few items when it is about the query's radius), so the walk of the grid is in the same order in
// every frame and every run, whatever order the scatter's atomics wrote them in and whichever slots the
// particles landed in: two particles with identical state are interchangeable. An item is 8 words:
// position (3), slot, velocity (3), spare.
import prism_generated::particle_grid_sort::{dead, settings};
import bevy_prism::dispatch::linear_index;

// Is the held item `w` before the stored item at word offset `b` (position, then velocity)?
fn held_before(w: array<u32, 8>, b: u32) -> bool {
    for (var j = 0u; j < 7u; j++) {
        if j == 3u {
            continue;
        }
        let x = bitcast<f32>(w[j]);
        let y = bitcast<f32>(dead[b + j]);
        if x < y {
            return true;
        }
        if x > y {
            return false;
        }
    }
    return false;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let c = linear_index(gid, nwg, 64u);
    if c >= settings.cells {
        return;
    }
    let first = dead[settings.starts + c];
    let end = dead[settings.starts + c + 1u];
    for (var a = first + 1u; a < end; a++) {
        let o = settings.items + a * 8u;
        var w = array<u32, 8>(dead[o], dead[o + 1u], dead[o + 2u], dead[o + 3u], dead[o + 4u], dead[o + 5u], dead[o + 6u], dead[o + 7u]);
        var k = a;
        loop {
            if k == first {
                break;
            }
            let po = settings.items + (k - 1u) * 8u;
            if !held_before(w, po) {
                break;
            }
            let qo = settings.items + k * 8u;
            for (var j = 0u; j < 8u; j++) {
                dead[qo + j] = dead[po + j];
            }
            k = k - 1u;
        }
        let qo = settings.items + k * 8u;
        for (var j = 0u; j < 8u; j++) {
            dead[qo + j] = w[j];
        }
    }
}
