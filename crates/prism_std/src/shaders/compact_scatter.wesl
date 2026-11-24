// prism_std: compactação — cada bloco refaz o scan dos flags, soma o deslocamento do bloco e
// copia os elementos marcados (p.x palavras de 32 bits cada). A thread do último elemento
// escreve a contagem. p.y = slot.
import {{K}}::{flags, src, dst, count, sums, info, p};
import prism_std::common::{BLOCK, ITEMS, wg_linear, wg_scan};

fn body(lid: u32, wg: u32, lane: u32, sgs: u32) {
    let s = p.y * 4u;
    let n = info[s];
    let b0 = info[s + 1u];
    let words = p.x;
    let base = wg * BLOCK + lid * ITEMS;
    var keep: array<u32, 4>;
    var t = 0u;
    for (var k = 0u; k < ITEMS; k++) {
        let i = base + k;
        var f = 0u;
        if i < n && flags[i] != 0u {
            f = 1u;
        }
        keep[k] = f;
        t += f;
    }
    let r = wg_scan(lid, t, lane, sgs);
    var pos = r.x;
    if wg < b0 {
        pos += sums[wg];
    }
    for (var k = 0u; k < ITEMS; k++) {
        let i = base + k;
        if i < n {
            if keep[k] == 1u {
                for (var w = 0u; w < words; w++) {
                    dst[pos * words + w] = src[i * words + w];
                }
            }
            if i == n - 1u {
                count[0] = pos + keep[k];
            }
        }
        pos += keep[k];
    }
}

{{ENTRY}}
