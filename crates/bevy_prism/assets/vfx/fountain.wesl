// Effect module of the particles example (prism_particles): the Phase 2 fountain — an upward jet
// from a slowly turning cone, with gravity and a little drag. Collision with the scene comes from
// the pool (#[particles(collide = Depth)]); the color is a gradient of the particle's speed and
// its alpha follows a curve over the life (both baked tables of the module's parameters).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::cone;
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::fountain::{params, by_speed, fade};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = cone(in.seed, 17.0, 0.18);
    let sway = vec3<f32>(cos(in.time * 0.7), 0.0, sin(in.time * 0.7)) * 0.04;
    p.pos = in.origin + s.position + sway;
    p.vel = s.direction * (7.5 + random(in.seed ^ 0x93u) * 2.5);
    p.life = 3.0 + random(in.seed ^ 0xe7u) * 2.0;
    p.size = 0.03;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, 0.02, in.dt);
    // Fell off screen or behind an object (where the depth can't hold it): dies.
    if q.pos.y < -0.3 {
        q.life = 0.0;
    }
    let t = life01(q);
    let c = by_speed(clamp(length(q.vel) / 10.0, 0.0, 1.0));
    q.color = vec4<f32>(c.rgb * (1.2 - 0.6 * t), c.a * fade(t));
    return q;
}
