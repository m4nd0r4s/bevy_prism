// Erro de SINTAXE (falha no parser do WESL).
import game::boids::Boid;
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x
    var b: Boid;   // <- linha 8: falta `;` na linha 7
    boids[i] = b;
}
