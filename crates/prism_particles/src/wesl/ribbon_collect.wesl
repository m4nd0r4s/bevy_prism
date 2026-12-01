// prism_particles, ribbons (FrameStart): the compaction of a ribbon type, in one kernel. Every drawn
// slot appends `(ribbon_order, slot)` to `keys` and `vals`; the sorts that follow (first by order,
// then, stably, by `ribbon_id`, see `ribbon_rekey.wesl`) put the points of each ribbon in a row, in
// the order they were spawned.
import prism_generated::particle_ribbon_collect::{particles, looks, instances, count, keys, vals, settings};
import bevy_prism::dispatch::linear_index;

const F_ACTIVE: u32 = 1u;
const F_VISIBLE: u32 = 8u;

var<workgroup> scan: array<u32, 256>;
var<workgroup> wg_base: u32;

fn cold_word(base: u32, w: u32) -> u32 {
    return bitcast<u32>(looks[base + (w >> 2u)][w & 3u]);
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
    if drawn {
        let k = wg_base + scan[li] - 1u;
        vals[k] = i;
        keys[k] = cold_word(i * settings.stride, settings.ribbon_order);
    }
}
