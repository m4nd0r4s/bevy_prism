// Partículas: monta as instâncias desenhadas na ordem da ordenação (de trás para frente),
// só as vivas: despachado com Dispatch::indirect a partir da contagem do Compact.
import prism_generated::gather::{particles, vals, count, draw};
import bevy_prism::dispatch::linear_index;
import bevy_prism::instances::InstanceTransform;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    if k >= count[0] { return; }
    let p = particles[vals[k]];
    let t = clamp(p.age / p.life, 0.0, 1.0);
    let speed = clamp(length(p.vel) / 10.0, 0.0, 1.0);
    let hot = vec3(1.0, 0.55, 0.15);
    let cold = vec3(0.15, 0.45, 1.0);
    let rgb = mix(cold, hot, speed) * (1.2 - 0.6 * t);
    let alpha = 0.45 * (1.0 - t * t);
    draw[k] = InstanceTransform(vec4(p.pos, 0.03), vec4(rgb, alpha));
}
