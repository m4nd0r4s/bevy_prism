// prism_std: histogram (bin = data[i] >> p.x; values with bin >= number of bins are
// ignored). Up to 4096 bins the workgroup accumulates in shared memory (local atomics) and
// adds into the global buffer at the end; above that, global atomics. p.y = slot (TILE
// elements per block).
import {{K}}::{data, bins, info, p};
import prism_std::common::{TILE, WG, wg_linear};

var<workgroup> local_bins: array<atomic<u32>, 4096>;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let wg = wg_linear(wid, nwg);
    let n = info[p.y * 4u];
    let nb = arrayLength(&bins);
    let private_bins = nb <= 4096u;
    if private_bins {
        for (var j = lid; j < nb; j += WG) {
            atomicStore(&local_bins[j], 0u);
        }
    }
    workgroupBarrier();
    for (var k = 0u; k < TILE / WG; k++) {
        let i = wg * TILE + k * WG + lid;
        if i < n {
            let b = data[i] >> p.x;
            if b < nb {
                if private_bins {
                    atomicAdd(&local_bins[b], 1u);
                } else {
                    atomicAdd(&bins[b], 1u);
                }
            }
        }
    }
    workgroupBarrier();
    if private_bins {
        for (var j = lid; j < nb; j += WG) {
            let c = atomicLoad(&local_bins[j]);
            if c > 0u {
                atomicAdd(&bins[j], c);
            }
        }
    }
}
