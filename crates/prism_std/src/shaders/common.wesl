// Módulo `prism_std::common` (registrado pelo PrismStdPlugin): constantes e o scan de workgroup
// usados pelos kernels do prism_std. Com o shader def SUBGROUPS o scan usa operações de
// subgroup; sem ele, memória compartilhada (Hillis-Steele).

// Threads por workgroup dos kernels 1D.
const WG: u32 = 256u;
// Elementos por thread nos kernels de scan/reduce.
const ITEMS: u32 = 4u;
// Elementos por workgroup (bloco) nos kernels de scan/reduce.
const BLOCK: u32 = 1024u;
// Início das somas de nível 1 no buffer de somas da arena.
const SUMS_L1: u32 = 524288u;
// Elementos por tile do radix sort e do histograma.
const TILE: u32 = 4096u;

// Índice linear do workgroup num dispatch possivelmente dobrado em Y.
fn wg_linear(wid: vec3<u32>, nwg: vec3<u32>) -> u32 {
    return wid.x + wid.y * nwg.x;
}

fn ceil_div(a: u32, b: u32) -> u32 {
    return (a + b - 1u) / b;
}

var<workgroup> scan_tmp: array<u32, 256>;
var<workgroup> scan_sg: array<u32, 64>;
var<workgroup> scan_total: u32;

// Scan exclusivo de `v` entre as 256 threads do workgroup: devolve (prefixo, total).
// Tem de ser chamado por todas as threads (controle de fluxo uniforme).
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
