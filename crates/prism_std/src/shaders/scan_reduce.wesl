// prism_std: soma de cada bloco de 1024 elementos (fase "reduce" do scan).
// p.x = nível (0: lê src, escreve sums[bloco]; 1: lê sums, escreve sums[SUMS_L1 + bloco]);
// p.y = slot; p.z = 1 para usar (src[i] != 0) como valor (compactação).
import {{K}}::{src, dst, sums, info, p};
import prism_std::common::{BLOCK, ITEMS, SUMS_L1, wg_linear, wg_scan};

fn body(lid: u32, wg: u32, lane: u32, sgs: u32) {
    let s = p.y * 4u;
    let n = info[s];
    let b0 = info[s + 1u];
    let b1 = info[s + 2u];
    let level0 = p.x == 0u;
    let count = select(b0, n, level0);
    let base = wg * BLOCK + lid * ITEMS;
    var t = 0u;
    for (var k = 0u; k < ITEMS; k++) {
        let i = base + k;
        if i < count {
            if level0 {
                var v = src[i];
                if p.z == 1u {
                    v = select(0u, 1u, v != 0u);
                }
                t += v;
            } else {
                t += sums[i];
            }
        }
    }
    let r = wg_scan(lid, t, lane, sgs);
    if lid == 0u {
        if level0 {
            if wg < b0 {
                sums[wg] = r.y;
            }
        } else if wg < b1 {
            sums[SUMS_L1 + wg] = r.y;
        }
    }
}

{{ENTRY}}
