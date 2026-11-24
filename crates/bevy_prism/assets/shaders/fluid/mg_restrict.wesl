// Fluido 2D, V-cycle (descida): resíduo r = rhs - L p no nível fino (2n×2n) somado em blocos
// 2×2 → lado direito do nível grosso (n×n). A soma (e não a média) já inclui o fator 4 do
// laplaciano com espaçamento 2. Também zera o chute inicial do nível grosso (`cp_out`).
import prism_generated::mg_restrict::{fp_in, frhs, crhs, cp_out, n};

fn residual(x: u32, y: u32) -> f32 {
    let nf = 2u * n;
    let i = y * nf + x;
    var s = 0.0;
    var k = 0.0;
    if x > 0u { s += fp_in[i - 1u]; k += 1.0; }
    if x + 1u < nf { s += fp_in[i + 1u]; k += 1.0; }
    if y > 0u { s += fp_in[i - nf]; k += 1.0; }
    if y + 1u < nf { s += fp_in[i + nf]; k += 1.0; }
    return frhs[i] - (s - k * fp_in[i]);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= n || id.y >= n { return; }
    let x = 2u * id.x;
    let y = 2u * id.y;
    let i = id.y * n + id.x;
    crhs[i] = residual(x, y) + residual(x + 1u, y) + residual(x, y + 1u) + residual(x + 1u, y + 1u);
    cp_out[i] = 0.0;
}
