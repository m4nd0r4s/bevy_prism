// Exemplo shading_models: módulo do material `Toon` (model = Toon). O surface() é o mesmo nos cinco;
// só o modelo de luz muda.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_toon;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_toon::params.tint.rgb;
    s.roughness = shading_toon::params.roughness;
    s.custom = shading_toon::params.custom;
    return s;
}
