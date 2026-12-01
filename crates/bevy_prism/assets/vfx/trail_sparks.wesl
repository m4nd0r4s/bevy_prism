// vfx_trails example: a burst of sparks thrown out of a point (a one-shot played by `play_vfx`).
// Fast and short-lived: drawn as stretched quads (`ParticleRender::stretched`), so each spark is a
// streak along its velocity.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::{gravity, drag};
import prism_generated::trail_sparks::{params, heat};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.origin;
    p.vel = random_direction(in.seed) * params.speed * (0.35 + 0.65 * random(in.seed ^ 0x51u));
    p.life = 0.55 + 0.5 * random(in.seed ^ 0x52u);
    p.size = 0.045;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, 0.7, in.dt);
    q.color = heat(life01(q));
    return q;
}
