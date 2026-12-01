// prism_particles, per camera (AfterPrepass): the sort key (back to front) and the compaction in one
// kernel. A slot is drawn when it is alive, its instance is active and visible (a culled or hidden
// instance is simulated but not drawn) and its instance's bounds are inside this view. Each drawn
// slot appends `(key, slot)` to `keys` and `vals` (a workgroup reserves its range with one atomic
// on `count[0]`, so the order inside a workgroup is the slot order and between workgroups free:
// the sort that follows does not care). Without sorting (`settings.sorted == 0`) only the slots go
// to `vals`, for the draw order is free.
import prism_generated::particle_keys::{particles, keys, vals, count, instances, settings, view};
import bevy_prism::particles::view::sphere_in_view;
import bevy_prism::dispatch::linear_index;

const F_ACTIVE: u32 = 1u;
const F_VISIBLE: u32 = 8u;

var<workgroup> scan: array<u32, 256>;
var<workgroup> wg_base: u32;

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let i = linear_index(gid, nwg, 256u);
    var drawn = false;
    var key = 0xffffffffu;
    if i < settings.n_slots {
        let row = instances[i / settings.stride];
        let drawable = (row.flags & (F_ACTIVE | F_VISIBLE)) == (F_ACTIVE | F_VISIBLE);
        if drawable && particles[i].life > 0.0 && (settings.cull == 0u || sphere_in_view(view.clip_from_world, row.bounds)) {
            drawn = true;
            let dp = -(view.view_from_world * vec4<f32>(particles[i].pos, 1.0)).z;
            key = ~bitcast<u32>(max(dp, 0.0));
        }
    }
    // Inclusive scan of the workgroup's drawn flags (stable inside the workgroup).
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
        if settings.sorted != 0u {
            keys[k] = key;
        }
    }
}
