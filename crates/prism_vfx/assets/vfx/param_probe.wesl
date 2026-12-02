// Test: copies the instance's first parameter slot into the velocity, so a test can read the
// parameters of a Vfx back from the particles. `bias` is a module parameter (set-level binding), added to the life.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::probe;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.vel = in.instance.params[0].xyz;
    p.life = 50.0 + probe::params.bias;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
