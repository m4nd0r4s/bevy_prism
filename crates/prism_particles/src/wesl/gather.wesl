// prism_particles: the drawn instances, in `vals` order (sorted or not), live ones only:
// dispatched indirectly from the Compact count. The cold buffer is read as `vec4`s with the
// layout's stride, so one kernel serves every layout: every cold struct starts with
// (color: vec4) and (size, rotation: f32, f32, pad, pad).
import prism_generated::particle_gather::{particles, looks, vals, count, draw, extras, settings};
import bevy_prism::dispatch::linear_index;
import bevy_prism::instances::InstanceTransform;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    if k >= count[0] { return; }
    let i = vals[k];
    let base = i * settings.stride;
    let color = looks[base];
    let head = looks[base + 1u];
    draw[k] = InstanceTransform(vec4<f32>(particles[i].pos, head.x), color);
    if settings.extras != 0u {
        let life01 = clamp(particles[i].age / max(particles[i].life, 1.0e-6), 0.0, 1.0);
        extras[k] = vec4<f32>(head.y, life01, particles[i].age, bitcast<f32>(i));
    }
}
