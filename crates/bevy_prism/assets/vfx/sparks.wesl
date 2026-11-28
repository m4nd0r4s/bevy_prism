// vfx example: sparks from a grinder — a fan of fast, hot particles that fall,
// bounce off the ground and the blocks (collision against the depth, from prism_vfx) and cool down.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random3, life01};
import prism_generated::sparks;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r = random3(in.seed);
    let dir = normalize(vec3<f32>(1.0, 0.55 + 0.35 * r.y, 0.35 * r.z));
    p.vel = dir * sparks::params.speed * (0.6 + 0.4 * random(in.seed ^ 0x77u));
    p.life = 1.0 + 1.5 * random(in.seed ^ 0x88u);
    p.size = 0.05;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= sparks::params.gravity * in.dt;
    let t = life01(q);
    let hot = vec3<f32>(1.0, 0.85, 0.45);
    let cold = vec3<f32>(0.9, 0.25, 0.05);
    q.color = vec4<f32>(mix(hot, cold, t) * (1.5 - t), 1.0 - t);
    return q;
}
