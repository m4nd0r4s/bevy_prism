// vfx_trails example: a smoke plume that is lit (`ParticleLighting::Lit`: the emitter's ambient plus
// the scene's directional light, with a spherical normal). This module only moves the particles
// and sets their size and tone; the shading is the material's, and follows the light as it moves.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::random;
import bevy_prism::particles::shape::disc;
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::plume::{params, size_over_life, tone};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let s = disc(in.seed, 0.25);
    p.pos = in.origin + s.position;
    p.vel = vec3<f32>(0.0, params.rise * (0.8 + 0.4 * random(in.seed ^ 0x71u)), 0.0);
    p.life = 3.2 + 1.6 * random(in.seed ^ 0x72u);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel += curl_noise(q.pos * 0.5, in.time * 0.3) * params.swirl * in.dt;
    q.vel = drag(q.vel, 0.3, in.dt);
    let t = life01(q);
    q.size = size_over_life(t);
    q.color = tone(t);
    return q;
}
