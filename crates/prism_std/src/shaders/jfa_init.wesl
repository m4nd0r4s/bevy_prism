// prism_std: jump flooding, início — cada pixel semente (canal r > 0.5) guarda a própria
// coordenada (x | y << 16); os outros, 0xffffffff.
import {{K}}::{seeds, coords_in, coords_out};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    _ = arrayLength(&coords_in);
    let size = textureDimensions(seeds);
    if gid.x >= size.x || gid.y >= size.y {
        return;
    }
    var c = 0xffffffffu;
    if textureLoad(seeds, vec2<i32>(gid.xy), 0).r > 0.5 {
        c = gid.x | (gid.y << 16u);
    }
    coords_out[gid.y * size.x + gid.x] = c;
}
