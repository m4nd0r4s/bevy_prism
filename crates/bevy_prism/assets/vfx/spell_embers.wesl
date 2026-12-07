// spell_arena example: the sub-emitter of the impact sparks. Where each spark dies (`Spawn::on_death_of`
// in the same frame) a couple of embers are left: tiny, slow, drifting up and flickering out.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::random::{random, random_direction};
import bevy_prism::particles::forces::{drag, curl_noise};
import prism_generated::spell_embers::{params, fade};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.parent.pos;
    p.vel = in.parent.vel * 0.12 + random_direction(in.seed) * params.speed + vec3<f32>(0.0, params.rise, 0.0);
    p.life = params.life * (0.5 + random(in.seed ^ 0x41u));
    p.size = params.size * (0.5 + random(in.seed ^ 0x42u));
    p.color = vec4<f32>(in.instance.params[0].rgb * params.glow, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel += curl_noise(q.pos * 1.3, in.time * 0.7) * 0.9 * in.dt;
    q.vel = drag(q.vel, 1.1, in.dt);
    let t = life01(q);
    let flicker = 0.6 + 0.4 * sin(in.time * 40.0 + f32(in.index) * 1.7);
    q.color = vec4<f32>(in.instance.params[0].rgb * params.glow * fade(t).a * flicker, 1.0);
    q.size = p.size * (1.0 - 0.7 * t);
    return q;
}
