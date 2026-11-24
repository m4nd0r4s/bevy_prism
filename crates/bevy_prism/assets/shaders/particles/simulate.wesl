// Partículas, passo global (FrameStart): nasce (fonte), integra (gravidade) e morre.
// `life <= 0` marca uma partícula morta; uma morta renasce com probabilidade `sim.spawn` por frame.
import prism_generated::simulate::{particles, sim};
import particles::types::Particle;

fn hash(x0: u32) -> u32 {
    var x = x0 * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return (x >> 22u) ^ x;
}

fn rand01(seed: u32) -> f32 {
    return f32(hash(seed) & 0xffffffu) / 16777216.0;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&particles) { return; }
    var p = particles[i];
    let seed = i * 9u + sim.frame * 7919u;
    if p.life <= 0.0 {
        if rand01(seed) >= sim.spawn { return; }
        // Fonte: jato para cima, aberto num cone que gira devagar.
        let a = rand01(seed + 1u) * 6.2831853;
        let r = sqrt(rand01(seed + 2u)) * 3.6;
        let swirl = vec2(cos(sim.time * 0.7), sin(sim.time * 0.7)) * 0.8;
        let h = vec2(cos(a), sin(a)) * r + swirl;
        p.pos = vec3(0.0, 0.3, 0.0) + vec3(h.x, 0.0, h.y) * 0.05;
        p.vel = vec3(h.x, 7.5 + rand01(seed + 3u) * 2.5, h.y);
        p.age = 0.0;
        p.life = 3.0 + rand01(seed + 4u) * 2.0;
        particles[i] = p;
        return;
    }
    p.vel.y -= 9.8 * sim.dt;
    p.pos += p.vel * sim.dt;
    p.age += sim.dt;
    // Morre de velhice ou abaixo do plano de corte (caiu fora da tela ou atrás de um objeto,
    // onde a depth não mostra o chão).
    if p.age > p.life || p.pos.y < -0.3 { p.life = 0.0; }
    particles[i] = p;
}
