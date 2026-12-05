// Test (tests/vfx.rs): rain falling to the floor (collide = Depth) with an `on_collide` hook. The hook runs a
// frame after the depth collision: it counts the collisions it saw in `custom.x`, keeps the fastest in
// `custom.y` and the last normal's Y in `custom.z`.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, CollideInput};
import bevy_prism::particles::random::random3;
import prism_generated::rain_hook;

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
    q.vel.y -= rain_hook::params.gravity * in.dt;
    return q;
}

fn on_collide(in: CollideInput, p: Particle) -> Particle {
    var q = p;
    q.custom.x += 1.0;
    q.custom.y = max(q.custom.y, in.speed);
    q.custom.z = in.normal.y;
    return q;
}
