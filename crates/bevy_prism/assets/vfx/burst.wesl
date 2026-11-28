// vfx example: a rocket's explosion (sub-emitter). Each child spawns where the rocket died,
// in a sphere of velocities, with the rocket's color; it falls, bounces off the ground and the blocks
// (collision against the prepass depth, from prism_vfx) and fades out.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random_direction, life01};
import bevy_prism::color::hsv_to_rgb;
import prism_generated::burst;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.parent.pos;
    let speed = burst::params.speed * (0.6 + 0.4 * random(in.seed ^ 0x44u));
    p.vel = in.parent.vel * 0.25 + random_direction(in.seed) * speed;
    p.life = 1.6 + 1.2 * random(in.seed ^ 0x55u);
    p.size = 0.1;
    let hue = fract(in.parent.custom.x + 0.08 * random(in.seed ^ 0x66u));
    p.color = vec4<f32>(hsv_to_rgb(vec3<f32>(hue, 0.75, 1.0)), 1.0);
    p.custom = p.color;
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= burst::params.gravity * in.dt;
    q.vel *= 1.0 - burst::params.drag * in.dt;
    let t = life01(q);
    q.color = vec4<f32>(q.custom.rgb * (1.4 - t), 1.0 - t * t);
    return q;
}
