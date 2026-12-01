// prism_particles: the drawn instances, in `vals` order (sorted or not), live ones only:
// dispatched indirectly from the Compact count. The cold buffer is read as `vec4`s with the
// layout's stride, so one kernel serves every layout: every cold struct starts with
// (color: vec4) and (size, rotation: f32, f32, pad, pad).
// With `settings.stats` it also counts the inversions of the draw order (`keys` ascending: none)
// into the type's counters, so the check costs no pass of its own.
import prism_generated::particle_gather::{particles, looks, vals, count, draw, extras, keys, counters, settings};
import bevy_prism::dispatch::linear_index;
import bevy_prism::instances::InstanceTransform;

const T_INVERSIONS: u32 = 3u;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    let n = count[0];
    if k >= n { return; }
    let i = vals[k];
    let base = i * settings.stride;
    let color = looks[base];
    let head = looks[base + 1u];
    draw[k] = InstanceTransform(vec4<f32>(particles[i].pos, head.x), color);
    if settings.extras != 0u {
        let life01 = clamp(particles[i].age / max(particles[i].life, 1.0e-6), 0.0, 1.0);
        extras[k] = vec4<f32>(head.y, life01, particles[i].age, bitcast<f32>(i));
    }
    if settings.stats != 0u && k + 1u < n && keys[k] > keys[k + 1u] {
        atomicAdd(&counters[T_INVERSIONS], 1u);
    }
}
