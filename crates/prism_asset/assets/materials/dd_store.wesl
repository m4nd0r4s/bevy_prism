// A storage texture a kernel writes (tests/dynamic_data.rs, prism-c9z.10): `textureLoad`, no sampler.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_store;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let size = textureDimensions(dd_store::field);
    let texel = min(vec2<u32>(in.uv * vec2<f32>(size)), size - 1u);
    s.base_color = textureLoad(dd_store::field, texel).rgb;
    return s;
}
