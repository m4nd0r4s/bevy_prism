// vfx_weather example: snow. Flakes are born in a box above the yard and fall slowly, wobbling in a
// curl noise; the world's wind pushes the ones that are still falling. A flake that hits a collider
// STICKS (the emitter's response): it stops dead where it landed, and `update` leaves it alone
// (only a falling flake feels the wind and the wobble), so the roof, the crates and the boulder
// collect snow until the flakes' lives end and they fade.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::forces::curl_noise;
import prism_generated::weather_snow::{params, wind};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let r1 = random(in.seed);
    let r2 = random(in.seed ^ 0x9e37u);
    let r3 = random(in.seed ^ 0x51a1u);
    p.pos = in.origin + vec3<f32>(params.half_x * (2.0 * r1 - 1.0), params.top + 2.0 * r3, params.half_z * (2.0 * r2 - 1.0));
    p.vel = vec3<f32>(0.0, -params.fall * (0.7 + 0.6 * r3), 0.0);
    p.life = 9.0;
    p.size = params.size * (0.6 + 0.8 * random(in.seed ^ 0x77u));
    p.color = vec4<f32>(0.92, 0.96, 1.0, 0.9);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    // A stuck flake has no velocity left: it stays, and fades over the last of its life.
    if q.vel.y > -0.2 {
        q.color.a = 0.9 * (1.0 - smoothstep(0.75, 1.0, life01(q)));
        return q;
    }
    // Falling: a gentle turbulence, and the horizontal part of the wind.
    let t = curl_noise(q.pos * 0.45, in.time * 0.35) * params.wobble;
    q.vel.x += (t.x + wind(q.pos, vec3<f32>(q.vel.x, 0.0, q.vel.z), in.time).x) * in.dt;
    q.vel.z += (t.z + wind(q.pos, vec3<f32>(q.vel.x, 0.0, q.vel.z), in.time).z) * in.dt;
    q.vel.x = clamp(q.vel.x, -6.0, 6.0);
    q.vel.z = clamp(q.vel.z, -6.0, 6.0);
    return q;
}
