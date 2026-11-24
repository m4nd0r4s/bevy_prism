// Partículas: termos das verificações, somados com Sum<u32> do prism_std.
//   below[i]    = 1 se a partícula está viva e abaixo do chão (y < -0,05), em qualquer lugar
//                 (inclui as que caem fora da tela ou atrás de objetos: só informativo)
//   unsorted[k] = 1 se keys[k] > keys[k + 1] (a ordenação falhou)
import prism_generated::stats::{particles, keys, below, unsorted};

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let n = arrayLength(&keys);
    if i >= n { return; }
    let p = particles[i];
    below[i] = select(0u, 1u, p.life > 0.0 && p.pos.y < -0.05);
    unsorted[i] = select(0u, 1u, i + 1u < n && keys[i] > keys[i + 1u]);
}
