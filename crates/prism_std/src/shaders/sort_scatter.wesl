// prism_std: radix sort, espalhamento estável. Cada tile processa as suas chaves em pedaços de
// 256: ordena o pedaço pelo dígito na memória compartilhada (splits de 1 bit com o scan de
// workgroup, estáveis) e grava cada chave em offsets[dígito * tiles + tile] + chaves do mesmo
// dígito já gravadas neste tile + posição dentro do pedaço. p.x = shift; p.y = slot das chaves.
import {{K}}::{keys_in, vals_in, keys_out, vals_out, offsets, info, p};
import prism_std::common::{TILE, WG, wg_linear, wg_scan};

var<workgroup> sk: array<u32, 256>;
var<workgroup> sv: array<u32, 256>;
var<workgroup> sd: array<u32, 256>;
var<workgroup> run: array<u32, 256>;
var<workgroup> start: array<u32, 256>;
var<workgroup> base: array<u32, 256>;

fn body(lid: u32, tile: u32, lane: u32, sgs: u32) {
    let s = p.y * 4u;
    let n = info[s];
    let tiles = info[s + 1u];
    run[lid] = 0u;
    if tile < tiles {
        base[lid] = offsets[lid * tiles + tile];
    }
    workgroupBarrier();
    for (var c = 0u; c < TILE / WG; c++) {
        let chunk = tile * TILE + c * WG;
        if chunk >= n {
            break;
        }
        let i = chunk + lid;
        let valid = i < n;
        var key = 0xffffffffu;
        var val = 0u;
        var d = 256u;
        if valid {
            key = keys_in[i];
            @if(VALUES) {
                val = vals_in[i];
            }
            d = (key >> p.x) & 255u;
        }
        // Pedaço incompleto: um bit a mais (os inválidos, dígito 256, vão para o fim).
        let nbits = select(8u, 9u, chunk + WG > n);
        for (var b = 0u; b < nbits; b++) {
            let bit = (d >> b) & 1u;
            let r = wg_scan(lid, 1u - bit, lane, sgs);
            let dst = select(r.y + lid - r.x, r.x, bit == 0u);
            sk[dst] = key;
            sv[dst] = val;
            sd[dst] = d;
            workgroupBarrier();
            key = sk[lid];
            val = sv[lid];
            d = sd[lid];
            workgroupBarrier();
        }
        if d < 256u && (lid == 0u || sd[lid - 1u] != d) {
            start[d] = lid;
        }
        workgroupBarrier();
        if d < 256u {
            let o = base[d] + run[d] + lid - start[d];
            keys_out[o] = key;
            @if(VALUES) {
                vals_out[o] = val;
            }
        }
        workgroupBarrier();
        if d < 256u && (lid == WG - 1u || sd[lid + 1u] != d) {
            run[d] += lid - start[d] + 1u;
        }
        workgroupBarrier();
    }
}

{{ENTRY}}
