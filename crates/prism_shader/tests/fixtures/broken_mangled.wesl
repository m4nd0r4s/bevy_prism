// Erro num identificador importado (mangled no WGSL composto).
import game::boids::{Boid, MAGIC};
import game::bindings::boids;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var b: Boid;
    b.flags = 2u * MAGIC; // <- linha 8
    boids[id.x] = b;
}
