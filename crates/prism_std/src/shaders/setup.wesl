// prism_std: computes n, the blocks per level and the indirect arguments of an arena "slot".
// p.x = elements per workgroup at level 0; p.y = slot; p.z = mode (0: n = arrayLength(src);
// 1: n = 256 * tiles of slot p.w, for the radix sort digit histogram; 2: `src` is a counter buffer and
// n = max(src[p.w], 1), a sort over the first `count` keys).
import {{K}}::{src, info, args, p};
import prism_std::common::{BLOCK, TILE, ceil_div};

fn write_args(o: u32, w: u32) {
    let y = max(ceil_div(w, 65535u), 1u);
    args[o] = ceil_div(w, y);
    args[o + 1u] = y;
    args[o + 2u] = 1u;
}

@compute @workgroup_size(1)
fn main() {
    var n: u32;
    if p.z == 0u {
        n = arrayLength(&src);
    } else if p.z == 2u {
        n = max(src[p.w], 1u);
    } else {
        n = 256u * ceil_div(info[p.w * 4u], TILE);
    }
    let b0 = ceil_div(n, p.x);
    let b1 = ceil_div(b0, BLOCK);
    let s = p.y * 4u;
    info[s] = n;
    info[s + 1u] = b0;
    info[s + 2u] = b1;
    write_args(p.y * 6u, b0);
    write_args(p.y * 6u + 3u, b1);
}
