// prism_std: jump flooding, um passo de alcance p.x. p.y, p.z = largura, altura.
import {{K}}::{coords_in, coords_out, p};

fn dist2(a: vec2<i32>, c: u32) -> u32 {
    let d = a - vec2<i32>(i32(c & 0xffffu), i32(c >> 16u));
    return u32(d.x * d.x + d.y * d.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = i32(p.y);
    let h = i32(p.z);
    let xy = vec2<i32>(gid.xy);
    if xy.x >= w || xy.y >= h {
        return;
    }
    let k = i32(p.x);
    var best = coords_in[u32(xy.y * w + xy.x)];
    var best_d = 0xffffffffu;
    if best != 0xffffffffu {
        best_d = dist2(xy, best);
    }
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let q = xy + vec2<i32>(dx, dy) * k;
            if q.x < 0 || q.y < 0 || q.x >= w || q.y >= h {
                continue;
            }
            let c = coords_in[u32(q.y * w + q.x)];
            if c != 0xffffffffu {
                let d = dist2(xy, c);
                if d < best_d {
                    best_d = d;
                    best = c;
                }
            }
        }
    }
    coords_out[u32(xy.y * w + xy.x)] = best;
}
