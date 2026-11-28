// Demo `toon_scene`: superfície dos personagens e objetos (model = Toon). A cor vem do material;
// `stripes` > 0 pinta listras horizontais (o chapéu) para a mesma cor não virar uma mancha só.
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
    // Bandas (x), highlight (y), rim (z), suavidade da aresta (w): bevy_prism::shading::toon.
    s.custom = vec4<f32>(toon_paint::params.bands, 0.03, 0.5, 0.08);
    return s;
}
