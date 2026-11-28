// Test: particles that do not die (long lifetime), at rest at the origin.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::steady;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = steady::params.life;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
