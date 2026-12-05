// Erosion step 1 (pipe model, Mei et al. 2007): the outflow of each cell to its four neighbors,
// accelerated by the difference of the water surfaces and scaled so a cell never gives away more
// water than it has. Flux layout: x = to (x-1), y = to (x+1), z = to (y-1), w = to (y+1).
import prism_generated::flux::{terrain_in, flux_in, flux_out, params};

fn surface(p: vec2<i32>, n: vec2<i32>) -> f32 {
    let t = textureLoad(terrain_in, clamp(p, vec2<i32>(0), n - 1), 0);
    return t.x + t.y;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec2<i32>(textureDimensions(terrain_in));
    let p = vec2<i32>(id.xy);
    if any(p >= n) { return; }
    let dt = params[0].x;
    let t = textureLoad(terrain_in, p, 0);
    let h = t.x + t.y;
    var f = textureLoad(flux_in, p, 0);
    let dh = vec4<f32>(
        h - surface(p + vec2<i32>(-1, 0), n),
        h - surface(p + vec2<i32>(1, 0), n),
        h - surface(p + vec2<i32>(0, -1), n),
        h - surface(p + vec2<i32>(0, 1), n),
    );
    f = max(f * 0.995 + dt * 9.81 * dh, vec4<f32>(0.0));
    let total = f.x + f.y + f.z + f.w;
    f = f * min(1.0, t.y / max(total * dt, 1e-7));
    if p.x == 0 { f.x = 0.0; }
    if p.x == n.x - 1 { f.y = 0.0; }
    if p.y == 0 { f.z = 0.0; }
    if p.y == n.y - 1 { f.w = 0.0; }
    textureStore(flux_out, id.xy, f);
}
