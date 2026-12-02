// ParticleSim tests (tests/particle_sim.rs): particles that rise at `params.rise` m/s from a random
// sideways start, and live `params.life` seconds.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import bevy_prism::particles::random::random;
import prism_generated::sim_rise::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = params.life;
    p.vel = vec3<f32>(random(in.seed) - 0.5, params.rise, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
