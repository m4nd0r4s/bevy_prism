// Module `prism_std::common` (registered by PrismStdPlugin): constants and the workgroup scan
// used by the prism_std kernels. With the SUBGROUPS shader def the scan uses subgroup
// operations; without it, shared memory (Hillis-Steele).

// Threads per workgroup in the 1D kernels.
const WG: u32 = 256u;
// Elements per thread in the scan/reduce kernels.
const ITEMS: u32 = 4u;
// Elements per workgroup (block) in the scan/reduce kernels.
const BLOCK: u32 = 1024u;
// Start of the level-1 sums in the arena's sums buffer.
const SUMS_L1: u32 = 524288u;
// Elements per tile in the radix sort and the histogram.
const TILE: u32 = 4096u;

// Linear workgroup index in a dispatch possibly folded into Y.
fn wg_linear(wid: vec3<u32>, nwg: vec3<u32>) -> u32 {
    return wid.x + wid.y * nwg.x;
}

fn ceil_div(a: u32, b: u32) -> u32 {
    return (a + b - 1u) / b;
}

var<workgroup> scan_tmp: array<u32, 256>;
var<workgroup> scan_sg: array<u32, 64>;
var<workgroup> scan_total: u32;

// Exclusive scan of `v` across the workgroup's 256 threads: returns (prefix, total).
// Must be called by every thread (uniform control flow).
@if(SUBGROUPS)
fn wg_scan(lid: u32, v: u32, lane: u32, sg_size: u32) -> vec2<u32> {
    let incl = subgroupInclusiveAdd(v);
    let sid = lid / sg_size;
    if lane == sg_size - 1u {
        scan_sg[sid] = incl;
    }
    workgroupBarrier();
    if lid == 0u {
        let nsg = (WG + sg_size - 1u) / sg_size;
        var acc = 0u;
        for (var i = 0u; i < nsg; i++) {
            let t = scan_sg[i];
            scan_sg[i] = acc;
            acc += t;
        }
        scan_total = acc;
    }
    workgroupBarrier();
    let r = vec2<u32>(scan_sg[sid] + incl - v, scan_total);
    workgroupBarrier();
    return r;
}

@if(!SUBGROUPS)
fn wg_scan(lid: u32, v: u32, lane: u32, sg_size: u32) -> vec2<u32> {
    var x = v;
    scan_tmp[lid] = x;
    workgroupBarrier();
    for (var off = 1u; off < WG; off = off << 1u) {
        var add = 0u;
        if lid >= off {
            add = scan_tmp[lid - off];
        }
        workgroupBarrier();
        x += add;
        scan_tmp[lid] = x;
        workgroupBarrier();
    }
    let total = scan_tmp[WG - 1u];
    workgroupBarrier();
    return vec2<u32>(x - v, total);
}
