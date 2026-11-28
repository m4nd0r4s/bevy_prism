// 2D fluid, step 3: velocity divergence. "Staggered" discretization over the collocated
// grid: `vel[x].x` is cell x's left face and `vel[y].y` its top face, so
// div = (u[x+1] - u[x]) + (v[y+1] - v[y]). Walls have zero normal velocity.
// Also zeroes the pressure (`p_out`, swapped right after): Jacobi's initial guess is 0. Reusing
// the previous frame's pressure would apply again a gradient that was already subtracted.
import prism_generated::divergence::{vel_in, div, p_out};

const N: u32 = 512u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= N || id.y >= N { return; }
    let i = id.y * N + id.x;
    var ul = 0.0; var ur = 0.0; var vt = 0.0; var vb = 0.0;
    if id.x > 0u { ul = vel_in[i].x; }
    if id.x + 1u < N { ur = vel_in[i + 1u].x; }
    if id.y > 0u { vt = vel_in[i].y; }
    if id.y + 1u < N { vb = vel_in[i + N].y; }
    div[i] = (ur - ul) + (vb - vt);
    p_out[i] = 0.0;
}
