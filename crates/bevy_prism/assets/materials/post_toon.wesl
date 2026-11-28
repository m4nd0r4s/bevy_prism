// post_effects example: Toon surface (model = Toon) under the outline.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::post_toon;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = post_toon::params.tint.rgb;
    s.roughness = 0.5;
    s.custom = vec4<f32>(3.0, 0.04, 0.6, 0.08);
    return s;
}
