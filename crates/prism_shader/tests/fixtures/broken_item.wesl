// Import de ITEM inexistente num módulo que existe (falha no compositor WESL).
import game::boids::{Boid, Bpid};
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    var b: Bpid;
    boids[i] = b;
}
