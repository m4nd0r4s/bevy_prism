// A1: uses only TYPES/consts from the generated module `game::boids`; declares the bindings locally.
import game::boids::{Boid, FLAG_ALIVE, MAGIC};

struct Params { scale: f32, count: u32, pad0: u32, pad1: u32 }
@group(0) @binding(0) var<storage, read_write> boids: array<Boid>;
@group(0) @binding(1) var<uniform> params: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.count) { return; }
    var b: Boid;
    b.position = vec3<f32>(f32(i), MAGIC, params.scale);
    b.velocity = vec3<f32>(1.0, 2.0, 3.0) * f32(i);
    b.flags = FLAG_ALIVE | (i << 8u);
    boids[i] = b;
}
