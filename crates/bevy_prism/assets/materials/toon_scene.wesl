// `toon_scene` demo: surface of the characters and props (model = Toon). The color comes from the material;
// `stripes` > 0 paints horizontal stripes (the hat) so a single color doesn't turn into one flat blob.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::toon_paint;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var c = toon_paint::params.tint.rgb;
    let k = toon_paint::params.stripes;
    if k > 0.0 && fract(in.world_position.y * k) < 0.5 {
        c = toon_paint::params.accent.rgb;
    }
    s.base_color = c;
    s.roughness = 0.5;
    // Bands (x), highlight (y), rim (z), edge softness (w): bevy_prism::shading::toon.
    s.custom = vec4<f32>(toon_paint::params.bands, 0.03, 0.5, 0.08);
    return s;
}
