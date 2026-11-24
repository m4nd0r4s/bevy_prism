// Shader do usuário: importa tipos e bindings de módulos gerados pelo Rust.
import game::boids::{Boid, FLAG_ALIVE};
import game::bindings::{boids, params};

struct Local { a: f32, b: vec3<f32>, c: vec2<f32> }

@group(0) @binding(0) var<storage, read> positions: array<vec3<f32>>;
@group(0) @binding(1) var<storage, read_write> locals: array<Local>;
@group(0) @binding(2) var tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<storage, read> unused: array<f32>;

override WG_SCALE: f32 = 1.0;
override USE_FAST: bool = true;

@compute @workgroup_size(64, 1, 1)
fn simulate(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.count) { return; }
    var b: Boid;
    b.position = positions[i] * WG_SCALE;
    b.flags = FLAG_ALIVE;
    boids[i] = b;
    locals[i].a = params.scale;
}

@compute @workgroup_size(8, 8)
fn clear(@builtin(global_invocation_id) id: vec3<u32>) {
    textureStore(tex, vec2<i32>(id.xy), vec4<f32>(0.0));
}
