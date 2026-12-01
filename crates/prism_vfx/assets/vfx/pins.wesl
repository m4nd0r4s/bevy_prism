// Test (tests/layout.rs): a layout with no velocity (`Pin`): particles stay where they spawn.
import prism_generated::pin::{Pin, SpawnInput, UpdateInput};
import bevy_prism::particles::random::random3;

fn spawn(in: SpawnInput) -> Pin {
    var p = in.particle;
    p.pos = in.origin + random3(in.seed);
    p.life = 1000.0;
    p.size = 0.2;
    return p;
}

fn update(in: UpdateInput, p: Pin) -> Pin {
    return p;
}
