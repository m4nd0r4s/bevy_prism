// prism_std: calcula n, os blocos por nível e os argumentos indiretos de um "slot" da arena.
// p.x = elementos por workgroup no nível 0; p.y = slot; p.z = modo (0: n = arrayLength(src);
// 1: n = 256 * tiles do slot p.w, para o histograma de dígitos do radix sort).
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
