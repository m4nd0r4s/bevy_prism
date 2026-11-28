// Módulo do USUÁRIO de `ShadingCloth` (tests/shading_models.rs; model = Cloth): só o surface();
// light()/ambient() vêm de bevy_prism::shading::cloth. `params.custom` vai para `Surface.custom`
// (0 = os padrões do modelo).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shading_cloth;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_cloth::params.base_color.rgb;
    s.metallic = shading_cloth::params.metallic;
    s.roughness = shading_cloth::params.roughness;
    s.custom = shading_cloth::params.custom;
    return s;
}
