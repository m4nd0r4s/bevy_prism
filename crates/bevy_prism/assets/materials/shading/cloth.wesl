// Exemplo shading_models: módulo do material `Cloth` (model = Cloth). O surface() é o mesmo nos cinco;
// só o modelo de luz muda.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_cloth;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_cloth::params.tint.rgb;
    s.roughness = shading_cloth::params.roughness;
    s.custom = shading_cloth::params.custom;
    return s;
}
