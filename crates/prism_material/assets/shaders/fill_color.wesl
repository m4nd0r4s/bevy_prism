// Test kernel (tests/surface_storage_texture.rs): fills the whole storage texture with `value`.
import prism_generated::fill_color::{out, value};

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out);
    if id.x < size.x && id.y < size.y {
        textureStore(out, id.xy, value);
    }
}
