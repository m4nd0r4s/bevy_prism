// Error on an imported identifier (mangled in the composed WGSL).
import game::boids::{Boid, MAGIC};
import game::bindings::boids;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var b: Boid;
    b.flags = 2u * MAGIC; // <- line 8
    boids[id.x] = b;
}
