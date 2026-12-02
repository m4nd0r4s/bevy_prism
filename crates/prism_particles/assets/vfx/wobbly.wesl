// Test (tests/fields.rs): a module with a bool, a struct and vector curves; only its schema is read.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::wobbly::params;

fn spawn(in: SpawnInput) -> Particle {
    return in.particle;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
