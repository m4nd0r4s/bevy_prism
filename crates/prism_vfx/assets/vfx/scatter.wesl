// Test (tests/vfx_sim.rs): particles scattered in a sphere around the instance, each with a hash of
// the instance seed, that live `life` seconds and do not move.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import bevy_prism::particles::random::random_in_sphere;
import prism_generated::scatter;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.origin + random_in_sphere(in.seed);
    p.life = scatter::params.life;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
