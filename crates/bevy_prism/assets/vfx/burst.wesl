// vfx example: a rocket's explosion (sub-emitter). Each child spawns where the rocket died, on a
// sphere of directions, with the rocket's color. It falls, drags, bounces off the ground and the
// blocks (collision against the prepass depth, from prism_particles) and burns out: a gradient
// takes it from white-hot through the rocket's color to a fading ember, a curve shrinks it.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::sphere;
import bevy_prism::particles::forces::{gravity, drag};
import bevy_prism::color::hsv_to_rgb;
import prism_generated::burst::{params, size_over_life, glow};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.parent.pos;
    let dir = sphere(in.seed, 1.0, 0.0).direction;
    let speed = params.speed * (0.6 + 0.4 * random(in.seed ^ 0x44u));
    p.vel = in.parent.vel * 0.25 + dir * speed;
    p.life = 1.6 + 1.2 * random(in.seed ^ 0x55u);
    p.size = 0.1;
    let hue = fract(in.parent.custom.x + 0.08 * random(in.seed ^ 0x66u));
    p.custom = vec4<f32>(hsv_to_rgb(vec3<f32>(hue, 0.75, 1.0)), 1.0);
    p.color = p.custom;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -params.gravity, 0.0), in.dt);
    q.vel = drag(q.vel, params.drag, in.dt);
    let t = life01(q);
    // `glow`: rgb multiplies the explosion's color (above 1 it burns white), a is the alpha.
    let g = glow(t);
    q.color = vec4<f32>(q.custom.rgb * g.rgb, g.a);
    q.size = 0.1 * size_over_life(t);
    return q;
}
