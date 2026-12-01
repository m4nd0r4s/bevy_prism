// The sparks effect of docs/guide/contracts.md written as a raw `Kernel`: this file owns the
// `@compute` entry point, the respawn policy and the integration. Prism only generates the
// bindings (`prism_generated::sparks_raw`) and schedules the dispatch.
import prism_generated::sparks_raw::{sparks, params};

fn hash(x0: u32) -> u32 {
    var x = x0 * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return (x >> 22u) ^ x;
}

fn rand01(seed: u32) -> f32 {
    return f32(hash(seed) & 0xffffffu) / 16777216.0;
}

@compute @workgroup_size(64)
fn update(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&sparks) { return; }
    var s = sparks[i];
    if s.age >= s.life {
        // Dead (or never born): respawn at the origin with a fresh velocity and life.
        let seed = i * 4u + params.frame * 0x9e3779b9u;
        s.pos = vec3<f32>(0.0);
        s.vel = vec3<f32>(rand01(seed) - 0.5, 0.6 + 0.4 * rand01(seed + 1u), rand01(seed + 2u) - 0.5) * params.speed;
        s.age = 0.0;
        s.life = 0.8 + 0.6 * rand01(seed + 3u);
    }
    s.vel.y -= params.gravity * params.dt;
    s.pos += s.vel * params.dt;
    s.age += params.dt;
    sparks[i] = s;
}
