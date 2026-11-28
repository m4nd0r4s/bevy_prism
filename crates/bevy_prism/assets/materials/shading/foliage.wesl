// Exemplo shading_models: módulo do material `Foliage` (model = Foliage). O surface() é o mesmo nos cinco;
// só o modelo de luz muda.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_foliage;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_foliage::params.tint.rgb;
    s.roughness = shading_foliage::params.roughness;
    s.custom = shading_foliage::params.custom;
    return s;
}
