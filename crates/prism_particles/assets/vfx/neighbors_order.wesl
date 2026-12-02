// Test (tests/neighbors.rs): every particle walks its neighbours (grid with `Emitter::ordered_neighbors`)
// and checks that, inside one cell, they come in the order of their state: position, then velocity,
// compared component by component. `custom.x` = neighbours found, `custom.y` = pairs out of order inside a
// cell, `custom.z` = a sum over the neighbours that depends on the order they are added in.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::neighbors_order::{params, neighbors, next_neighbor, frame};
import bevy_prism::particles::grid::{cell_coord_in, cell_index};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position;
    p.vel = vec3<f32>(0.0);
    p.life = 1000.0;
    return p;
}

// Is state `a` before state `b` (position first, then velocity)?
fn before(ap: vec3<f32>, av: vec3<f32>, bp: vec3<f32>, bv: vec3<f32>) -> bool {
    let ka = array<f32, 6>(ap.x, ap.y, ap.z, av.x, av.y, av.z);
    let kb = array<f32, 6>(bp.x, bp.y, bp.z, bv.x, bv.y, bv.z);
    for (var i = 0u; i < 6u; i++) {
        if ka[i] < kb[i] {
            return true;
        }
        if ka[i] > kb[i] {
            return false;
        }
    }
    return false;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    var it = neighbors(p.pos, params.radius, in.slot);
    var n = 0.0;
    var bad = 0.0;
    var sum = 0.0;
    var last_cell = 0xffffffffu;
    var last_pos = vec3<f32>(0.0);
    var last_vel = vec3<f32>(0.0);
    loop {
        let nb = next_neighbor(&it);
        if !nb.found {
            break;
        }
        let c = cell_index(cell_coord_in(nb.pos, frame.grid_cell, frame.grid_plane), frame.grid_dim);
        if c == last_cell && before(nb.pos, nb.vel, last_pos, last_vel) {
            bad += 1.0;
        }
        last_cell = c;
        last_pos = nb.pos;
        last_vel = nb.vel;
        n += 1.0;
        // Wildly different magnitudes: the rounding depends on the order of the additions.
        sum += (nb.pos.x * 1.0e6 + nb.pos.z) * (1.0 + 1.0e-3 * nb.pos.y);
    }
    q.custom = vec4<f32>(n, bad, sum, 0.0);
    return q;
}
