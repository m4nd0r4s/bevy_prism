// Nonexistent identifier: Bevy's WESL (without `validate`/eval) lets it through; naga catches it.
import game::boids::{Boid, FLAG_ALIVE};
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    var b: Boid;
    b.flags = FLAG_ALIVE + NOT_DECLARED; // <- line 9: nonexistent identifier
    boids[i] = b;
}
