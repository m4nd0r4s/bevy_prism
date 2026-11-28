// 2D fluid, V-cycle (downward): residual r = rhs - L p on the fine level (2n×2n) summed in 2×2
// blocks → right-hand side of the coarse level (n×n). The sum (not the average) already includes
// the factor 4 of the Laplacian with spacing 2. Also zeroes the coarse level's initial guess
// (`cp_out`).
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
