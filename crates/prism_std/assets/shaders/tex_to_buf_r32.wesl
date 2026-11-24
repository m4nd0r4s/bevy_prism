// Testes: copia uma storage texture r32float para um buffer de f32.
import prism_generated::tex_to_buf_r32::{tex, out};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(tex);
    if gid.x >= size.x || gid.y >= size.y {
        return;
    }
    out[gid.y * size.x + gid.x] = textureLoad(tex, vec2<i32>(gid.xy)).r;
}
