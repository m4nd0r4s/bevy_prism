// prism_std: radix sort, count — histogram of the digit (8 bits starting at p.x) of each tile
// of TILE keys, written to hist[digit * tiles + tile]. p.y = keys slot.
import {{K}}::{keys, hist, info, p};
import prism_std::common::{TILE, WG, wg_linear};

var<workgroup> h: array<atomic<u32>, 256>;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let tile = wg_linear(wid, nwg);
    let s = p.y * 4u;
    let n = info[s];
    let tiles = info[s + 1u];
    atomicStore(&h[lid], 0u);
    workgroupBarrier();
    for (var k = 0u; k < TILE / WG; k++) {
        let i = tile * TILE + k * WG + lid;
        if i < n {
            atomicAdd(&h[(keys[i] >> p.x) & 255u], 1u);
        }
    }
    workgroupBarrier();
    if tile < tiles {
        hist[lid * tiles + tile] = atomicLoad(&h[lid]);
    }
}
