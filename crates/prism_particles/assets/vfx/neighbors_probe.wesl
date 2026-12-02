// Test (tests/neighbors.rs): every particle counts the neighbours within 1 m and sums their
// velocity's x (set to the emit's `user`), from the grid snapshot. The result is in `custom`.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::neighbors_probe::{params, neighbors, next_neighbor};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position;
    p.vel = vec3<f32>(f32(in.emit_user), 0.0, 0.0);
    p.life = 1000.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    var it = neighbors(p.pos, params.radius, in.slot);
    var n = 0.0;
    var sum = 0.0;
    loop {
        let nb = next_neighbor(&it);
        if !nb.found {
            break;
        }
        n += 1.0;
        sum += nb.vel.x;
    }
    q.custom = vec4<f32>(n, sum, 0.0, 0.0);
    return q;
}
