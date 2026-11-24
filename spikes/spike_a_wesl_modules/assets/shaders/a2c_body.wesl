// A2c (fallback): corpo do usuário que usa `boids`/`params` SEM declarar nem importar;
// o Rust concatena as declarações geradas (merge de AST: imports no topo).
import game::boids::{Boid, FLAG_ALIVE, MAGIC};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.count) { return; }
    var b: Boid;
    b.position = vec3<f32>(f32(i), MAGIC, params.scale);
    b.velocity = vec3<f32>(1.0, 2.0, 3.0) * f32(i);
    b.flags = FLAG_ALIVE | (i << 8u);
    boids[i] = b;
}
