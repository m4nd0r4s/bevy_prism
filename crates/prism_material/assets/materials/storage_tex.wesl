// USER module of `StorageTexMat` (tests/surface_storage_texture.rs, prism-aov.29): the base
// color comes from a storage texture written by a kernel (`textureLoad`, no sampler).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::storage_tex_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let size = textureDimensions(storage_tex_mat::field);
    let texel = min(vec2<u32>(in.uv * vec2<f32>(size)), size - 1u);
    s.base_color = textureLoad(storage_tex_mat::field, texel).rgb;
    return s;
}
