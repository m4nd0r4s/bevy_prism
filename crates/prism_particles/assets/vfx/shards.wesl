// Test (tests/mesh_surface.rs): every particle spawns on the surface of the module's
// `#[mesh_sampler]` mesh, with the triangle's normal as its velocity direction, and stays there.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::shards::{params, surface};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = surface(in.seed);
    p.pos = in.origin + s.position;
    p.vel = s.direction * params.speed;
    p.life = 1000.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
