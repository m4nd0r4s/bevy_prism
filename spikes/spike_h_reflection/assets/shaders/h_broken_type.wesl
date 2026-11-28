// Deliberate TYPE error (passes the WESL compositor, fails in naga).
import game::boids::{Boid, FLAG_ALIVE, MAGIC};
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.count) { return; }
    var b: Boid;
    b.position = vec3<f32>(f32(i), MAGIC, params.scale);
    b.flags = MAGIC; // <- line 11: f32 assigned to u32
    boids[i] = b;
}
