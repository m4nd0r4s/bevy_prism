// Exemplo shading_models: módulo do material `Custom` (model = Custom). O surface() é o mesmo nos cinco;
// só o modelo de luz muda.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::LightInput;
import bevy_prism::light_std::{half_lambert, specular_ggx};
import prism_generated::shading_custom;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = shading_custom::params.tint.rgb;
    s.roughness = shading_custom::params.roughness;
    s.custom = shading_custom::params.custom;
    return s;
}

// Luz própria (model = Custom): half-Lambert (o lado de trás não fica preto) + o especular do
// StandardMaterial; sem ambient(), o indireto é o light_std::standard_ambient.
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    return half_lambert(l, s) + specular_ggx(l, s);
}
