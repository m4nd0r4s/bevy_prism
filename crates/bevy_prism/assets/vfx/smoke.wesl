// vfx example: a smoke plume from a chimney. Particles rise from a small disc, are pushed around by
// a curl-noise field (divergence free, so the plume swirls without bunching), swell and fade. The
// look (a soft flipbook puff, blended with the scene's depth) is `StdParticleMaterial`: this module
// only moves the particles and sets their size and color.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::disc;
import bevy_prism::particles::forces::{drag, curl_noise};
import bevy_prism::particles::orient::spin;
import prism_generated::smoke::{params, size_over_life, tone};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = disc(in.seed, 0.18);
    p.pos = in.origin + s.position;
    p.vel = vec3<f32>(0.0, params.rise * (0.8 + 0.4 * random(in.seed ^ 0x21u)), 0.0);
    p.life = 4.0 + 2.0 * random(in.seed ^ 0x22u);
    p.rotation = random(in.seed ^ 0x23u) * 6.2831853;
    p.custom = vec4<f32>(random(in.seed ^ 0x24u) * 2.0 - 1.0, 0.0, 0.0, 0.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel += curl_noise(q.pos * 0.45, in.time * 0.35) * params.swirl * in.dt;
    q.vel = drag(q.vel, 0.35, in.dt);
    q.rotation = spin(q.rotation, 0.25 * q.custom.x, in.dt);
    let t = life01(q);
    q.size = size_over_life(t);
    q.color = tone(t);
    return q;
}
