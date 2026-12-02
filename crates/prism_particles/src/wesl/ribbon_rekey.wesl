// prism_particles, ribbons: after the sort by `ribbon_order`, the key becomes the `ribbon_id` of each
// compacted particle, so a second, stable sort leaves the points ordered by (ribbon, order). It is
// dispatched indirectly over the live count (the sorts that follow only look at the first `count`
// keys), so the tail of the buffer is never touched.
import prism_generated::particle_ribbon_rekey::{looks, vals, keys, count, settings};
import bevy_prism::dispatch::linear_index;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    if k < atomicLoad(&count[0]) {
        let w = settings.ribbon_id;
        keys[k] = bitcast<u32>(looks[vals[k] * settings.stride + (w >> 2u)][w & 3u]);
    }
}
