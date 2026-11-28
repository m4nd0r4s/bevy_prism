// 2D fluid, step 5: projection, v -= ∇p (backward difference, the adjoint of the forward
// divergence: div(∇p) is exactly Jacobi's 5-point Laplacian). Wall faces = 0.
import prism_generated::project::{vel_in, vel_out, p_in};

const N: u32 = 512u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= N || id.y >= N { return; }
    let i = id.y * N + id.x;
    var u = vel_in[i];
    if id.x == 0u { u.x = 0.0; } else { u.x -= p_in[i] - p_in[i - 1u]; }
    if id.y == 0u { u.y = 0.0; } else { u.y -= p_in[i] - p_in[i - N]; }
    vel_out[i] = u;
}
