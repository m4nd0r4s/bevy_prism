// Per-workgroup u32 sum (256 threads × 16 elements each) with a reduction in `var<workgroup>`;
// the 64-bit total lives in `total[0]` (lo) + `total[1]` (hi), with the carry detected from the
// old value returned by `atomicAdd`.
import prism_generated::sum_chunk::{input, total};

const WG: u32 = 256u;
const PER: u32 = 16u;

var<workgroup> partial: array<u32, 256>;

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let n = arrayLength(&input);
    let base = wg.x * WG * PER + li;
    var s = 0u;
    for (var k = 0u; k < PER; k++) {
        let i = base + k * WG;
        if i < n {
            s += input[i];
        }
    }
    partial[li] = s;
    workgroupBarrier();
    for (var stride = WG / 2u; stride > 0u; stride = stride / 2u) {
        if li < stride {
            partial[li] += partial[li + stride];
        }
        workgroupBarrier();
    }
    if li == 0u {
        let v = partial[0];
        let old = atomicAdd(&total[0], v);
        if old + v < old {
            atomicAdd(&total[1], 1u);
        }
    }
}
