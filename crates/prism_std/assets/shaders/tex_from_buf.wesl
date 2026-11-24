// Testes: copia um buffer de vec4 (linha a linha) para uma storage texture rgba16float.
import prism_generated::tex_from_buf::{data, tex};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(tex);
    if gid.x >= size.x || gid.y >= size.y {
        return;
    }
    textureStore(tex, vec2<i32>(gid.xy), data[gid.y * size.x + gid.x]);
}
