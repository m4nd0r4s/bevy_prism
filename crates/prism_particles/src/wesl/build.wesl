// prism_particles, unsorted types (FrameStart): the compaction and the instance gather in ONE kernel.
// Every drawn slot (alive, its instance active and visible) appends its draw record to `draw` (and
// `extras`) at the next free place of `count[0]`: a workgroup scans its drawn flags (so the order inside a
// workgroup is the slot order), reserves its range with one atomic, and writes. The order between
// workgroups is free (an unsorted type does not promise one), the count is what the indirect draw
// reads, and no further dispatch is needed.
//
// The cold buffer is read as `vec4`s with the layout's stride, so one kernel serves every layout:
// every cold struct starts with (color: vec4) and (size, rotation: f32, f32, pad, pad); the roles
// the renderers read (`axis`, `frame`, the group) are read by word offset (`settings`).
import prism_generated::particle_build::{particles, looks, instances, count, draw, extras, settings};
import bevy_prism::dispatch::linear_index;
import bevy_prism::instances::InstanceTransform;

const F_ACTIVE: u32 = 1u;
const F_VISIBLE: u32 = 8u;
const NO_ROLE: u32 = 0xffffffffu;

var<workgroup> scan: array<u32, 256>;
var<workgroup> wg_base: u32;

fn cold_word(base: u32, w: u32) -> u32 {
    return bitcast<u32>(looks[base + (w >> 2u)][w & 3u]);
}

fn cold_f32(base: u32, w: u32) -> f32 {
    return looks[base + (w >> 2u)][w & 3u];
}

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let i = linear_index(gid, nwg, 256u);
    var drawn = false;
    if i < settings.n_slots {
        let f = instances[i / settings.slot_stride].flags;
        drawn = particles[i].life > 0.0 && (f & (F_ACTIVE | F_VISIBLE)) == (F_ACTIVE | F_VISIBLE);
    }
    scan[li] = select(0u, 1u, drawn);
    for (var off = 1u; off < 256u; off = off << 1u) {
        workgroupBarrier();
        var v = scan[li];
        if li >= off {
            v += scan[li - off];
        }
        workgroupBarrier();
        scan[li] = v;
    }
    workgroupBarrier();
    let total = scan[255];
    if li == 0u && total > 0u {
        wg_base = atomicAdd(&count[0], total);
    }
    workgroupBarrier();
    if !drawn {
        return;
    }
    let k = wg_base + scan[li] - 1u;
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
}
