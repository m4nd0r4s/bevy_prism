// Import of a module with a typo: `game::boid` instead of `game::boids`.
import game::boid::Boid;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var b: Boid;
}
