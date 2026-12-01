// vfx example: sparks from a grinder — a fan of fast, hot particles that fall, bounce off the
// ground and the blocks (collision against the depth, from prism_particles) and cool down along a
// gradient. The emitter's transform points its +Y along the grinder's throw, so the cone is
// written once, in the shape's own space.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::cone;
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::sparks::{params, size_over_life, heat};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = cone(in.seed, 26.0, 0.02);
    p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
    let dir = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz;
    p.vel = dir * params.speed * (0.6 + 0.4 * random(in.seed ^ 0x77u));
    p.life = 1.0 + 1.5 * random(in.seed ^ 0x88u);
    p.size = 0.05;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, 0.15, in.dt);
    let t = life01(q);
    q.color = heat(t);
    q.size = 0.05 * size_over_life(t);
    return q;
}
