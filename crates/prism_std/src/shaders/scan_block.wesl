// prism_std: scan of each 1024-element block plus the block offset.
// p.x = level: 0 → src → dst (exclusive or, with INCLUSIVE, inclusive), offset sums[block];
// 1 → sums[0..b0] in place, offset sums[SUMS_L1 + block]; 2 → sums[SUMS_L1..] in place
// (one workgroup). p.y = slot.
import {{K}}::{src, dst, sums, info, p};
import prism_std::common::{BLOCK, ITEMS, SUMS_L1, wg_linear, wg_scan};

fn body(lid: u32, wg: u32, lane: u32, sgs: u32) {
    let s = p.y * 4u;
    let n = info[s];
    let b0 = info[s + 1u];
    let b1 = info[s + 2u];
    let level = p.x;
    var count = n;
    var input_base = 0u;
    if level == 1u {
        count = b0;
    } else if level == 2u {
        count = b1;
        input_base = SUMS_L1;
    }
    let base = wg * BLOCK + lid * ITEMS;
    var vals: array<u32, 4>;
    var t = 0u;
    for (var k = 0u; k < ITEMS; k++) {
        let i = base + k;
        var v = 0u;
        if i < count {
            if level == 0u {
                v = src[i];
            } else {
                v = sums[input_base + i];
            }
        }
        vals[k] = v;
        t += v;
    }
    let r = wg_scan(lid, t, lane, sgs);
    var offset = 0u;
    let nblocks = select(select(1u, b1, level == 1u), b0, level == 0u);
    if wg < nblocks {
        if level == 0u {
            offset = sums[wg];
        } else if level == 1u {
            offset = sums[SUMS_L1 + wg];
        }
    }
    var acc = offset + r.x;
    for (var k = 0u; k < ITEMS; k++) {
        let i = base + k;
        let v = vals[k];
        if i < count {
            if level == 0u {
                @if(INCLUSIVE) {
                    dst[i] = acc + v;
                }
                @if(!INCLUSIVE) {
                    dst[i] = acc;
                }
            } else {
                sums[input_base + i] = acc;
            }
        }
        acc += v;
    }
}

{{ENTRY}}
