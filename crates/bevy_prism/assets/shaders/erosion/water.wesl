// Erosion step 2: the water's new depth (what flows in, what flows out, the rain) and its velocity,
// from the fluxes of step 1. The border is a sink (the sea): nothing stays there.
// params: [0] = (dt, base rain, capacity, dissolving), [1] = (depositing, evaporation, max depth, _),
// [2] = the brush (x, y, radius, rate), [3] = the storm (x, y, radius, rate); positions in texels.
import prism_generated::water::{terrain_in, terrain_out, flux_in, vel, params};

fn flux(p: vec2<i32>, n: vec2<i32>) -> vec4<f32> {
    if any(p < vec2<i32>(0)) || any(p >= n) { return vec4<f32>(0.0); }
    return textureLoad(flux_in, p, 0);
}

fn rain_at(fp: vec2<f32>) -> f32 {
    let b = params[2];
    let s = params[3];
    return params[0].y
        + b.w * smoothstep(b.z, 0.0, distance(fp, b.xy))
        + s.w * smoothstep(s.z, 0.0, distance(fp, s.xy));
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec2<i32>(textureDimensions(terrain_in));
    let p = vec2<i32>(id.xy);
    if any(p >= n) { return; }
    let dt = params[0].x;
    let t = textureLoad(terrain_in, p, 0);
    let f = flux(p, n);
    let in_l = flux(p + vec2<i32>(-1, 0), n).y;
    let in_r = flux(p + vec2<i32>(1, 0), n).x;
    let in_t = flux(p + vec2<i32>(0, -1), n).w;
    let in_b = flux(p + vec2<i32>(0, 1), n).z;
    let inflow = in_l + in_r + in_t + in_b;
    let outflow = f.x + f.y + f.z + f.w;
    var d = max(t.y + dt * (inflow - outflow) + dt * rain_at(vec2<f32>(p) + 0.5), 0.0);
    let wx = 0.5 * ((in_l - f.x) + (f.y - in_r));
    let wy = 0.5 * ((in_t - f.z) + (f.w - in_b));
    var v = vec2<f32>(wx, wy) / max(0.5 * (t.y + d), 0.06);
    let sp = length(v);
    if sp > 3.0 { v = v / sp * 3.0; }
    if p.x == 0 || p.y == 0 || p.x == n.x - 1 || p.y == n.y - 1 {
        d = 0.0;
        v = vec2<f32>(0.0);
    }
    textureStore(terrain_out, id.xy, vec4<f32>(t.x, d, t.z, t.w));
    textureStore(vel, id.xy, vec4<f32>(v, 0.0, 0.0));
}
