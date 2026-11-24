// Import de módulo com erro de digitação: `game::boid` em vez de `game::boids`.
import game::boid::Boid;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var b: Boid;
}
