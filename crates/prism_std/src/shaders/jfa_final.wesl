// prism_std: jump flooding, fim — distância (em pixels) até a semente mais próxima, ou
// p.x (sem sementes).
import {{K}}::{coords_in, coords_out, out, p};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    _ = arrayLength(&coords_out);
    let size = textureDimensions(out);
    if gid.x >= size.x || gid.y >= size.y {
        return;
    }
    let c = coords_in[gid.y * size.x + gid.x];
    var d = p.x;
    if c != 0xffffffffu {
        let v = vec2<f32>(f32(c & 0xffffu), f32(c >> 16u)) - vec2<f32>(gid.xy);
        d = length(v);
    }
    textureStore(out, vec2<i32>(gid.xy), vec4<f32>(d, 0.0, 0.0, 1.0));
}
