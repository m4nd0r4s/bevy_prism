// Test (tests/debug.rs, the picker's footprints): one particle at the origin moving along +x at
// `params.speed`, `params.size` wide.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import prism_generated::pick_shapes::params;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.life = 1000.0;
    p.pos = vec3<f32>(0.0, 0.0, 0.0);
    p.vel = vec3<f32>(params.speed, 0.0, 0.0);
    p.size = params.size;
    p.color = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    return p;
}
