// Módulo do USUÁRIO de `ShadingToon` (tests/shading_models.rs; model = Toon): só o surface();
// light()/ambient() vêm de bevy_prism::shading::toon. `params.custom` vai para `Surface.custom`
// (0 = os padrões do modelo).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_toon;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_toon::params.base_color.rgb;
    s.metallic = shading_toon::params.metallic;
    s.roughness = shading_toon::params.roughness;
    s.custom = shading_toon::params.custom;
    return s;
}
