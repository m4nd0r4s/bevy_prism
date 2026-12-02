// Test (tests/import_error.rs): imports a generated module that does not exist (the module is
// called `bad_import`, not `bad_imports`).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::bad_imports::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = params.life;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
