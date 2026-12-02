// Test: copies the instance's first parameter slot into the velocity, so a test can read the
// parameters of a Vfx back from the particles. `bias` is a module parameter (set-level binding), added to the life.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::probe;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.vel = in.instance.params[0].xyz;
    p.life = 50.0 + probe::params.bias;
    // The same field, per player: where a Vfx binds `bias` to one of its parameters this is the
    // player's own value; elsewhere it is `params.bias`.
    p.pos.y = probe::bias_for(in.instance);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
