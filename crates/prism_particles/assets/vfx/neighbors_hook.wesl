// Test (tests/neighbors.rs): a cluster of particles falls onto a plane; the `on_collide` hook of each counts
// the particles within 1 m with the neighbours grid, and writes it in `custom.x`.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, CollideInput};
import prism_generated::neighbors_hook::{params, neighbors, next_neighbor};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.emit_position + vec3<f32>(f32(in.index) * 0.02, 0.0, 0.0);
    p.vel = vec3<f32>(0.0, -10.0, 0.0);
    p.life = 1000.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}

fn on_collide(in: CollideInput, p: Particle) -> Particle {
    var q = p;
    var it = neighbors(p.pos, params.radius, in.slot);
    var n = 0.0;
    loop {
        let nb = next_neighbor(&it);
        if !nb.found {
            break;
        }
        n += 1.0;
    }
    q.custom.x = n;
    return q;
}
