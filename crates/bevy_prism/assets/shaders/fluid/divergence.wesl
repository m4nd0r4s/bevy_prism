// Fluido 2D, passo 3: divergência da velocidade. Discretização "staggered" sobre a grade
// colocada: `vel[x].x` é a face esquerda da célula x e `vel[y].y` a face de cima, então
// div = (u[x+1] - u[x]) + (v[y+1] - v[y]). As paredes têm velocidade normal 0.
// Também zera a pressão (`p_out`, trocada logo depois): o chute inicial do Jacobi é 0. Reusar
// a pressão do frame anterior aplicaria de novo um gradiente que já foi descontado.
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
