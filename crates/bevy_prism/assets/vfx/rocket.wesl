// vfx example: rockets. They leave the launch spot in a narrow cone, wobble through a curl-noise
// field and explode when they die (the `Burst` module is their sub-emitter:
// `on_death_of(rockets, n)`).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
import bevy_prism::particles::random::{random, random3};
import bevy_prism::particles::shape::cone;
import bevy_prism::particles::forces::{gravity, curl_noise};
import prism_generated::rocket;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r = random3(in.seed);
    let s = cone(in.seed, 6.0, 0.0);
    p.pos = in.origin + vec3<f32>(r.x * 2.5, 0.0, r.z * 1.5);
    p.vel = s.direction * rocket::params.speed * (0.85 + 0.3 * random(in.seed ^ 0x11u));
    p.life = 1.1 + 0.5 * random(in.seed ^ 0x22u);
    p.size = 0.09;
    // Explosion hue: the children read `parent.custom.x`.
    p.custom = vec4<f32>(random(in.seed ^ 0x33u), 0.0, 0.0, 0.0);
    p.color = vec4<f32>(1.0, 0.8, 0.5, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = gravity(q.vel, vec3<f32>(0.0, -rocket::params.gravity, 0.0), in.dt);
    q.vel += curl_noise(q.pos * 0.9, in.time) * 1.6 * in.dt;
    return q;
}
