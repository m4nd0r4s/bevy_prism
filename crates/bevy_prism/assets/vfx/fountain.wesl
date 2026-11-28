// Effect module of the particles example (prism_vfx): the Phase 2 fountain — an upward jet,
// spread in a slowly rotating cone, with gravity. Collision with the scene comes from prism_vfx
// (#[vfx(collide = Depth)]); the color comes from velocity and age.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, life01};
import prism_generated::fountain;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let a = random(in.seed) * 6.2831853;
    let r = sqrt(random(in.seed ^ 0x51u)) * 3.6;
    let swirl = vec2<f32>(cos(in.time * 0.7), sin(in.time * 0.7)) * 0.8;
    let h = vec2<f32>(cos(a), sin(a)) * r + swirl;
    p.pos = in.origin + vec3<f32>(h.x, 0.0, h.y) * 0.05;
    p.vel = vec3<f32>(h.x, 7.5 + random(in.seed ^ 0x93u) * 2.5, h.y);
    p.life = 3.0 + random(in.seed ^ 0xe7u) * 2.0;
    p.size = 0.03;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= fountain::params.gravity * in.dt;
    // Fell off screen or behind an object (where the depth can't hold it): dies.
    if q.pos.y < -0.3 {
        q.life = 0.0;
    }
    let t = life01(q);
    let speed = clamp(length(q.vel) / 10.0, 0.0, 1.0);
    let rgb = mix(vec3<f32>(0.15, 0.45, 1.0), vec3<f32>(1.0, 0.55, 0.15), speed) * (1.2 - 0.6 * t);
    q.color = vec4<f32>(rgb, 0.45 * (1.0 - t * t));
    return q;
}
