// Exported from vfx/graph_embers.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
import bevy_prism::particles::forces::{curl_noise, drag};
import bevy_prism::particles::random::{hash_seed, random};
import bevy_prism::particles::shape::disc;
import prism_generated::graph_embers;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    let shape = disc(in.seed, graph_embers::params.radius);
    let rise = graph_embers::rise_for(in.instance);
    let vel_seed = hash_seed(in.seed, 49u);
    let vel_random = random(vel_seed);
    let life_seed = hash_seed(in.seed, 119u);
    let life_random = random(life_seed);
    p.pos = (in.world_from_local * vec4<f32>(shape.position, 1.0)).xyz;
    p.vel = vec3<f32>(0.0, rise * (0.7 + 0.6 * vel_random), 0.0);
    p.life = graph_embers::params.life * (0.8 + 0.4 * life_random);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    let curl = curl_noise((p.pos - in.origin) * 0.5, in.time);
    let glow = graph_embers::color_over_life(life01(p));
    let shrink = graph_embers::size_over_life(life01(p));
    q.vel = drag(p.vel + curl * graph_embers::params.sway * in.dt, 0.4, in.dt);
    q.color = glow * graph_embers::params.tint;
    q.size = graph_embers::params.base_size * shrink;
    return q;
}
