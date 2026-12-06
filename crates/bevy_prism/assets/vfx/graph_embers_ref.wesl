// graph_particles example: the hand-written twin of `graph_embers.pgraph`. It does what the graph
// does with the same blocks and the same salts, written the way a person would; the example runs
// both and compares the particles.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::forces::{curl_noise, drag};
import bevy_prism::particles::random::{hash_seed, random};
import bevy_prism::particles::shape::disc;
import prism_generated::embers_ref::{params, size_over_life, color_over_life, rise_for};

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let shape = disc(in.seed, params.radius);
    p.pos = (in.world_from_local * vec4<f32>(shape.position, 1.0)).xyz;
    let speed = rise_for(in.instance) * (0.7 + 0.6 * random(hash_seed(in.seed, 49u)));
    p.vel = vec3<f32>(0.0, speed, 0.0);
    p.life = params.life * (0.8 + 0.4 * random(hash_seed(in.seed, 119u)));
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    // A gust that wanders (divergence-free noise, in the player's own frame), then a little drag.
    let curl = curl_noise((p.pos - in.origin) * 0.5, in.time);
    q.vel = drag(p.vel + curl * params.sway * in.dt, 0.4, in.dt);
    let t = life01(p);
    q.color = color_over_life(t) * params.tint;
    q.size = params.base_size * size_over_life(t);
    return q;
}
