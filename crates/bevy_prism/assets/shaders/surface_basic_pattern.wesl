// Kernel do exemplo surface_basic: pinta uma vez a textura procedural que o material amostra
// (#[texture]) e conta os pixels escritos (probe). Usa a biblioteca bevy_prism::{random, color}.
import prism_generated::paint_pattern::{canvas, probe};
import bevy_prism::random::xxhash32_2;
import bevy_prism::color::hsv_to_rgb;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(canvas);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    // Ladrilhos 16×16 com um matiz pseudoaleatório por ladrilho e uma borda escura.
    let cell = id.xy / 16u;
    let h = f32(xxhash32_2(cell) & 0xffffu) / 65535.0;
    let local = vec2<f32>(id.xy % 16u) / 15.0;
    let edge = min(min(local.x, 1.0 - local.x), min(local.y, 1.0 - local.y));
    let v = mix(0.35, 1.0, smoothstep(0.0, 0.12, edge));
    textureStore(canvas, id.xy, vec4<f32>(hsv_to_rgb(vec3<f32>(h, 0.35, v)), 1.0));
    atomicAdd(&probe[0], 1u);
}
