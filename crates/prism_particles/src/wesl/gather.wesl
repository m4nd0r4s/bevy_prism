// prism_particles: the drawn instances, in `vals` order (sorted or not), live ones only: dispatched
// indirectly from the finish kernel's arguments. The cold buffer is read as `vec4`s with the layout's
// stride (see `build.wesl`). With `settings.stats` it also counts the inversions of the draw order
// (`keys` ascending: none) into the type's counters, so the check costs no pass of its own.
// Thread 0 also zeroes the work cell of `count`, which the next camera's keys kernel (or the next
// frame's) appends to: nothing else reads it here.
import prism_generated::particle_gather::{particles, looks, vals, count, draw, extras, keys, counters, settings};
import bevy_prism::dispatch::linear_index;
import bevy_prism::instances::InstanceTransform;

const T_INVERSIONS: u32 = 3u;
const NO_ROLE: u32 = 0xffffffffu;

fn cold_word(base: u32, w: u32) -> u32 {
    return bitcast<u32>(looks[base + (w >> 2u)][w & 3u]);
}

fn cold_f32(base: u32, w: u32) -> f32 {
    return looks[base + (w >> 2u)][w & 3u];
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    if k == 0u {
        atomicStore(&count[0], 0u);
    }
    let n = atomicLoad(&count[settings.count_index]);
    if k >= n { return; }
    let i = vals[k];
    let p = particles[i];
    let base = i * settings.stride;
    let color = looks[base];
    let head = looks[base + 1u];
    draw[k] = InstanceTransform(vec4<f32>(p.pos, head.x), color);
    if settings.extras != 0u {
        let life01 = clamp(p.age / max(p.life, 1.0e-6), 0.0, 1.0);
        let e = k * settings.extras;
        extras[e] = vec4<f32>(head.y, life01, p.age, bitcast<f32>(i));
        if settings.extras == 3u {
            var frame = 0.0;
            if settings.frame != NO_ROLE {
                frame = cold_f32(base, settings.frame);
            }
            var axis = vec3<f32>(0.0, 1.0, 0.0);
            if settings.axis != NO_ROLE {
                axis = vec3<f32>(cold_f32(base, settings.axis), cold_f32(base, settings.axis + 1u), cold_f32(base, settings.axis + 2u));
            }
            var group = 0u;
            if settings.group != NO_ROLE {
                group = cold_word(base, settings.group);
            }
            extras[e + 1u] = vec4<f32>(p.vel, frame);
            extras[e + 2u] = vec4<f32>(axis, bitcast<f32>(group));
        }
    }
    if settings.extras == 3u && k + 1u == n {
        // The end of the list: an empty group, which no ribbon has (a ribbon's vertex hook reads
        // the instance after its own to join the strips).
        extras[(k + 1u) * 3u + 2u] = vec4<f32>(0.0, 0.0, 0.0, bitcast<f32>(NO_ROLE));
    }
    if settings.stats != 0u && k + 1u < n && keys[k] > keys[k + 1u] {
        atomicAdd(&counters[T_INVERSIONS], 1u);
    }
}
