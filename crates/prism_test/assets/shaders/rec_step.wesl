// Recovery: integra as partículas (estilo boids, sem vizinhança) e conta as válidas, isto é,
// com `magic` igual a `params[0]` (buffer com cópia na CPU, re-enviado pelo Bevy no recover).
import prism_generated::rec_step::{particles, params, stats};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&particles) { return; }
    var p = particles[i];
    p.pos = fract(p.pos + p.vel);
    particles[i] = p;
    if p.magic == params[0] && p.magic != 0u {
        atomicAdd(&stats[1], 1u);
    }
}
