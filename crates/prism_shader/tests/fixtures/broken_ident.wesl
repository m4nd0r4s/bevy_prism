// Identificador inexistente: o WESL do Bevy deixa passar; o naga pega.
import game::boids::{Boid, FLAG_ALIVE};
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    var b: Boid;
    b.flags = FLAG_ALIVE + NOT_DECLARED; // <- linha 9, coluna 28
    boids[i] = b;
}
