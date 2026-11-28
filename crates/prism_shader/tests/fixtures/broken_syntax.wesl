// SYNTAX error (fails in the WESL parser).
import game::boids::Boid;
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x
    var b: Boid;   // <- line 8: missing `;` on line 7
    boids[i] = b;
}
