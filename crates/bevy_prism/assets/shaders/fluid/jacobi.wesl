// 2D fluid, pressure: one damped Jacobi iteration (ω = 0.8) of L p = rhs on an n×n grid,
// 5-point Laplacian with Neumann at the walls (only neighbors inside the grid count).
// The same kernel serves every level of the V-cycle (n = 512, 256, .., 16). The damping is
// necessary: plain Jacobi doesn't damp the checkerboard mode (factor -1).
import prism_generated::jacobi::{p_in, p_out, rhs, n};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= n || id.y >= n { return; }
    let i = id.y * n + id.x;
    var s = 0.0;
    var k = 0.0;
    if id.x > 0u { s += p_in[i - 1u]; k += 1.0; }
    if id.x + 1u < n { s += p_in[i + 1u]; k += 1.0; }
    if id.y > 0u { s += p_in[i - n]; k += 1.0; }
    if id.y + 1u < n { s += p_in[i + n]; k += 1.0; }
    p_out[i] = mix(p_in[i], (s - rhs[i]) / k, 0.8);
}
