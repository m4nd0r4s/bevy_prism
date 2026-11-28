// Módulo do USUÁRIO de `ShadingFoliage` (tests/shading_models.rs; model = Foliage): só o surface();
// light()/ambient() vêm de bevy_prism::shading::foliage. `params.custom` vai para `Surface.custom`
// (0 = os padrões do modelo).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_foliage;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_foliage::params.base_color.rgb;
    s.metallic = shading_foliage::params.metallic;
    s.roughness = shading_foliage::params.roughness;
    s.custom = shading_foliage::params.custom;
    return s;
}
