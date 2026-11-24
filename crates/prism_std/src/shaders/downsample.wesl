// prism_std: um nível de mip — média 2×2 do nível anterior (bordas ímpares repetem o último
// texel).
import {{K}}::{src, dst};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let out_size = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    if xy.x >= out_size.x || xy.y >= out_size.y {
        return;
    }
    let in_max = vec2<i32>(textureDimensions(src)) - vec2<i32>(1);
    let b = xy * 2;
    let a = textureLoad(src, min(b, in_max), 0)
        + textureLoad(src, min(b + vec2<i32>(1, 0), in_max), 0)
        + textureLoad(src, min(b + vec2<i32>(0, 1), in_max), 0)
        + textureLoad(src, min(b + vec2<i32>(1, 1), in_max), 0);
    textureStore(dst, xy, a * 0.25);
}
