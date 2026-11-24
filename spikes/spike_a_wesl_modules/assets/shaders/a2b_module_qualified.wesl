// A2b: importa o MÓDULO de bindings e usa nomes qualificados (`bindings::boids`), como na proposta §5.3.
import game::boids::{Boid, FLAG_ALIVE, MAGIC};
import game::bindings;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= bindings::params.count) { return; }
    var b: Boid;
    b.position = vec3<f32>(f32(i), MAGIC, bindings::params.scale);
    b.velocity = vec3<f32>(1.0, 2.0, 3.0) * f32(i);
    b.flags = FLAG_ALIVE | (i << 8u);
    bindings::boids[i] = b;
}
