// Erosion step 4: the suspended sediment is carried along the velocity (semi-Lagrangian, bilinear),
// and a little of the water evaporates.
import prism_generated::transport::{terrain_in, terrain_out, vel, params};

fn sediment(p: vec2<i32>, n: vec2<i32>) -> f32 {
    return textureLoad(terrain_in, clamp(p, vec2<i32>(0), n - 1), 0).z;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec2<i32>(textureDimensions(terrain_in));
    let p = vec2<i32>(id.xy);
    if any(p >= n) { return; }
    let dt = params[0].x;
    let t = textureLoad(terrain_in, p, 0);
    let v = textureLoad(vel, id.xy).xy;
    let src = vec2<f32>(p) - v * dt;
    let i = vec2<i32>(floor(src));
    let f = src - floor(src);
    var s = mix(
        mix(sediment(i, n), sediment(i + vec2<i32>(1, 0), n), f.x),
        mix(sediment(i + vec2<i32>(0, 1), n), sediment(i + vec2<i32>(1, 1), n), f.x),
        f.y,
    );
    if p.x == 0 || p.y == 0 || p.x == n.x - 1 || p.y == n.y - 1 { s = 0.0; }
    textureStore(terrain_out, id.xy, vec4<f32>(t.x, t.y * (1.0 - params[1].y * dt), s, t.w));
}
