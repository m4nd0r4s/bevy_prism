// Test: rain falling from a box above the floor (gravity); collision is handled by prism_vfx.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import bevy_prism::particles::random::random3;
import prism_generated::rain_free;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r = random3(in.seed);
    p.pos = in.origin + vec3<f32>(r.x * 2.0, r.y * 0.5, r.z * 2.0);
    p.vel = vec3<f32>(0.0, -2.0, 0.0);
    p.life = 20.0;
    p.size = 0.05;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= rain_free::params.gravity * in.dt;
    return q;
}
