// Tests: copies a texture (texture_2d<f32>) into a vec4 buffer.
import prism_generated::tex_to_buf::{tex, out};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(tex);
    if gid.x >= size.x || gid.y >= size.y {
        return;
    }
    out[gid.y * size.x + gid.x] = textureLoad(tex, vec2<i32>(gid.xy), 0);
}
