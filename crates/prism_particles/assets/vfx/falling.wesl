// Test (tests/pool.rs): particles at rest at the emitter origin that fall with gravity.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::falling::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = 1000.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= params.gravity * in.dt;
    return q;
}
