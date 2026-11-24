// prism_std: redução (soma, mínimo, máximo, mínimo+máximo) de u32 ou f32 (FLOAT; os bits vêm
// como u32). constants::OP: 0 soma, 1 mínimo, 2 máximo, 3 mínimo e máximo.
// p.x = nível (0: src → pares em sums[2*bloco]; 1: pares → sums[SUMS_L1 + 2*bloco];
// 2: um workgroup, pares de SUMS_L1 → out). p.y = slot.
import {{K}}::{src, out, sums, info, p};
import prism_std::common::{BLOCK, ITEMS, SUMS_L1, WG, wg_linear};

@if(FLOAT) const MIN_ID: u32 = 0x7f800000u;
@if(FLOAT) const MAX_ID: u32 = 0xff800000u;
@if(!FLOAT) const MIN_ID: u32 = 0xffffffffu;
@if(!FLOAT) const MAX_ID: u32 = 0u;

@if(FLOAT)
fn add_(a: u32, b: u32) -> u32 {
    return bitcast<u32>(bitcast<f32>(a) + bitcast<f32>(b));
}
@if(FLOAT)
fn min_(a: u32, b: u32) -> u32 {
    return bitcast<u32>(min(bitcast<f32>(a), bitcast<f32>(b)));
}
@if(FLOAT)
fn max_(a: u32, b: u32) -> u32 {
    return bitcast<u32>(max(bitcast<f32>(a), bitcast<f32>(b)));
}
@if(!FLOAT)
fn add_(a: u32, b: u32) -> u32 {
    return a + b;
}
@if(!FLOAT)
fn min_(a: u32, b: u32) -> u32 {
    return min(a, b);
}
@if(!FLOAT)
fn max_(a: u32, b: u32) -> u32 {
    return max(a, b);
}

fn identity() -> vec2<u32> {
    if constants::OP == 0u {
        return vec2<u32>(0u, 0u);
    }
    if constants::OP == 1u {
        return vec2<u32>(MIN_ID, MIN_ID);
    }
    if constants::OP == 2u {
        return vec2<u32>(MAX_ID, MAX_ID);
    }
    return vec2<u32>(MIN_ID, MAX_ID);
}

fn combine(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    if constants::OP == 0u {
        return vec2<u32>(add_(a.x, b.x), 0u);
    }
    if constants::OP == 1u {
        return vec2<u32>(min_(a.x, b.x), 0u);
    }
    if constants::OP == 2u {
        return vec2<u32>(max_(a.x, b.x), 0u);
    }
    return vec2<u32>(min_(a.x, b.x), max_(a.y, b.y));
}

var<workgroup> red: array<vec2<u32>, 256>;

@if(SUBGROUPS)
fn wg_reduce(lid: u32, v: vec2<u32>, lane: u32, sgs: u32) -> vec2<u32> {
    var x = v;
    for (var m = 1u; m < sgs; m = m << 1u) {
        let o = vec2<u32>(subgroupShuffleXor(x.x, m), subgroupShuffleXor(x.y, m));
        x = combine(x, o);
    }
    if lane == 0u {
        red[lid / sgs] = x;
    }
    workgroupBarrier();
    var r = identity();
    if lid == 0u {
        let nsg = (WG + sgs - 1u) / sgs;
        for (var i = 0u; i < nsg; i++) {
            r = combine(r, red[i]);
        }
    }
    return r;
}

@if(!SUBGROUPS)
fn wg_reduce(lid: u32, v: vec2<u32>, lane: u32, sgs: u32) -> vec2<u32> {
    red[lid] = v;
    workgroupBarrier();
    for (var off = WG / 2u; off > 0u; off = off >> 1u) {
        if lid < off {
            red[lid] = combine(red[lid], red[lid + off]);
        }
        workgroupBarrier();
    }
    return red[0];
}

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
    var acc = identity();
    for (var k = 0u; k < ITEMS; k++) {
        let i = base + k;
        if i < count {
            if level == 0u {
                let v = src[i];
                acc = combine(acc, vec2<u32>(v, v));
            } else {
                let j = input_base + 2u * i;
                acc = combine(acc, vec2<u32>(sums[j], sums[j + 1u]));
            }
        }
    }
    let r = wg_reduce(lid, acc, lane, sgs);
    if lid == 0u {
        if level == 0u {
            if wg < b0 {
                sums[2u * wg] = r.x;
                sums[2u * wg + 1u] = r.y;
            }
        } else if level == 1u {
            if wg < b1 {
                sums[SUMS_L1 + 2u * wg] = r.x;
                sums[SUMS_L1 + 2u * wg + 1u] = r.y;
            }
        } else {
            out[0] = r.x;
            if constants::OP == 3u {
                out[1] = r.y;
            }
        }
    }
}

{{ENTRY}}
