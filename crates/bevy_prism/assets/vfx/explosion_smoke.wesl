// vfx_explosion example: the smoke. Dark, lit puffs (the material's cheap lighting: an ambient term
// and the scene's directional light, spherical normals) that rise, curl and swell, fading as they
// go. The size scales with the player's `scale` (parameter slot 1).
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_in_sphere};
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::explosion_smoke::{params, size_over_life, tone};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let scale = max(in.instance.params[1].x, 0.05);
    p.pos = in.origin + vec3<f32>(0.0, 0.5 * scale, 0.0) + random_in_sphere(in.seed ^ 0x21u) * 0.7 * scale;
    p.vel = random_in_sphere(in.seed ^ 0x22u) * params.speed * scale + vec3<f32>(0.0, params.rise * scale, 0.0);
    p.life = params.life * (0.75 + 0.5 * random(in.seed ^ 0x23u));
    p.rotation = random(in.seed ^ 0x24u) * 6.2831853;
    p.custom = vec4<f32>(random(in.seed ^ 0x25u), scale, 0.0, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel = drag(q.vel, 0.9, in.dt);
    q.vel += curl_noise(q.pos * 0.45, in.time * 0.35 + q.custom.x * 3.0) * 0.9 * in.dt;
    let t = life01(q);
    q.size = size_over_life(t) * q.custom.y;
    q.rotation += (q.custom.x - 0.5) * 0.6 * in.dt;
    q.color = tone(t);
    return q;
}
