// Erosion step 3: the water picks sediment up from the bed when it carries less than it could
// (capacity ~ steepness x speed x how deep it is) and drops it when it carries more. Hard rock
// gives up less (state.w scales the dissolving).
import prism_generated::erode::{terrain_in, terrain_out, vel, params};

fn bed(p: vec2<i32>, n: vec2<i32>) -> f32 {
    return textureLoad(terrain_in, clamp(p, vec2<i32>(0), n - 1), 0).x;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec2<i32>(textureDimensions(terrain_in));
    let p = vec2<i32>(id.xy);
    if any(p >= n) { return; }
    let t = textureLoad(terrain_in, p, 0);
    let gx = 0.5 * (bed(p + vec2<i32>(1, 0), n) - bed(p + vec2<i32>(-1, 0), n));
    let gy = 0.5 * (bed(p + vec2<i32>(0, 1), n) - bed(p + vec2<i32>(0, -1), n));
    let g2 = gx * gx + gy * gy;
    let sin_a = sqrt(g2 / (1.0 + g2));
    let speed = length(textureLoad(vel, id.xy).xy);
    let depth_k = saturate(t.y / params[1].z);
    let capacity = params[0].z * max(sin_a, 0.03) * speed * depth_k;
    var bedh = t.x;
    var sed = t.z;
    if sed < capacity {
        let a = params[0].w * t.w * (capacity - sed);
        bedh = max(t.x - a, 0.0);
        sed = sed + (t.x - bedh);
    } else {
        let a = params[1].x * (sed - capacity);
        bedh = t.x + a;
        sed = sed - a;
    }
    textureStore(terrain_out, id.xy, vec4<f32>(bedh, t.y, sed, t.w));
}
