// Test (tests/mesh_surface.rs): two `#[mesh_sampler]`s in one module. Even spawn indices land on the
// small mesh, odd ones on the big one; a mesh that has not loaded yet gives the origin.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import bevy_prism::particles::shape::ShapeSample;
import prism_generated::shards_two::{small, big};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    var s: ShapeSample;
    if (in.index & 1u) == 1u {
        s = big(in.seed);
    } else {
        s = small(in.seed);
    }
    p.pos = in.emit_position + s.position;
    p.life = 1000.0;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
