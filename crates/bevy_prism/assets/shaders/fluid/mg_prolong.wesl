// Fluido 2D, V-cycle (subida): soma ao nível fino (n×n) a correção do nível grosso (n/2),
// interpolada bilinearmente entre os centros das células.
import prism_generated::mg_prolong::{fp_in, fp_out, cp_in, n};

fn coarse(c: vec2<i32>) -> f32 {
    let nc = i32(n / 2u);
    let q = clamp(c, vec2(0), vec2(nc - 1));
    return cp_in[u32(q.y * nc + q.x)];
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= n || id.y >= n { return; }
    // Centro da célula fina em coordenadas da grade grossa (centros grossos nos inteiros).
    let q = vec2<f32>(id.xy) * 0.5 - 0.25;
    let a = vec2<i32>(floor(q));
    let t = q - floor(q);
    let top = mix(coarse(a), coarse(a + vec2(1, 0)), t.x);
    let bottom = mix(coarse(a + vec2(0, 1)), coarse(a + vec2(1, 1)), t.x);
    let i = id.y * n + id.x;
    fp_out[i] = fp_in[i] + mix(top, bottom, t.y);
}
