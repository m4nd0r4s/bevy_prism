// Erro de TIPO deliberado (passa no compositor WESL, falha no naga).
import game::boids::{Boid, FLAG_ALIVE, MAGIC};
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.count) { return; }
    var b: Boid;
    b.position = vec3<f32>(f32(i), MAGIC, params.scale);
    b.flags = MAGIC; // <- linha 11: f32 atribuído a u32
    boids[i] = b;
}
