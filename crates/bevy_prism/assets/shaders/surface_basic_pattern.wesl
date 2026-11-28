// Kernel of the surface_basic example: paints, once, the procedural texture the material samples
// (#[texture]) and counts the pixels written (probe). Uses the bevy_prism::{random, color} library.
import prism_generated::paint_pattern::{canvas, probe};
import bevy_prism::random::xxhash32_2;
import bevy_prism::color::hsv_to_rgb;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(canvas);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    // 16×16 tiles with a pseudo-random hue per tile and a dark border.
    let cell = id.xy / 16u;
    let h = f32(xxhash32_2(cell) & 0xffffu) / 65535.0;
    let local = vec2<f32>(id.xy % 16u) / 15.0;
    let edge = min(min(local.x, 1.0 - local.x), min(local.y, 1.0 - local.y));
    let v = mix(0.35, 1.0, smoothstep(0.0, 0.12, edge));
    textureStore(canvas, id.xy, vec4<f32>(hsv_to_rgb(vec3<f32>(h, 0.35, v)), 1.0));
    atomicAdd(&probe[0], 1u);
}
