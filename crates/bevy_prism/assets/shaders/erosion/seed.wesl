// Erosion seed (the `erosion` example): an island of smooth, ridged mountains with horizontal
// strata of hard and soft rock. State per texel (height in grid units, the texel's own size
// being 1): x = bed height, y = water depth, z = suspended sediment, w = rock hardness.
import prism_generated::seed::terrain_out;
import bevy_prism::noise::{fbm2, ridged2, domain_warp2};

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec2<f32>(textureDimensions(terrain_out));
    if any(vec2<f32>(id.xy) >= n) { return; }
    let uv = (vec2<f32>(id.xy) + 0.5) / n;
    let q = uv - 0.5;
    // Island mask: land inside, sea toward the border, with a wobbly coast.
    let wob = 0.10 * fbm2(uv * 3.0 + vec2<f32>(4.0, 9.0), 3, 2.0, 0.5);
    let r = length(q) * 2.0 + wob;
    let mask = smoothstep(0.98, 0.42, r);
    // Mountains: ridged noise on a warped domain, smooth at the texel scale.
    let w = domain_warp2(uv * 3.4, 0.45);
    let ridges = ridged2(w, 5, 2.1, 0.5);
    let body = fbm2(uv * 1.6 + vec2<f32>(11.0, 3.0), 4, 2.0, 0.5) * 0.5 + 0.5;
    let h = mask * (8.0 + 118.0 * (0.8 * ridges + 0.2 * body)) + 2.0;
    // Strata: bands of hard and soft rock that follow the height, bent by noise.
    let band = 0.5 + 0.5 * sin(h * 0.42 + 4.0 * fbm2(uv * 5.0, 3, 2.0, 0.5));
    let hardness = 0.28 + 0.72 * smoothstep(0.35, 0.65, band);
    textureStore(terrain_out, id.xy, vec4<f32>(h, 0.0, 0.0, hardness));
}
