// prism_std: um passe do blur gaussiano separável. p = (sigma, raio, direção x, direção y).
import {{K}}::{src, dst, p};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if xy.x >= size.x || xy.y >= size.y {
        return;
    }
    let sigma = p.x;
    let r = i32(p.y);
    let dir = vec2<i32>(i32(p.z), i32(p.w));
    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var k = -r; k <= r; k++) {
        let fk = f32(k);
        let w = exp(-fk * fk / (2.0 * sigma * sigma));
        let c = clamp(xy + dir * k, vec2<i32>(0), size - vec2<i32>(1));
        acc += w * textureLoad(src, c, 0);
        wsum += w;
    }
    textureStore(dst, xy, acc / wsum);
}
