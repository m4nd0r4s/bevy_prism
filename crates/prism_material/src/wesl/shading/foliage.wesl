// bevy_prism::shading::foliage — modelo pronto `Foliage` (#[material(model = Foliage)],
// docs/phase-5-design.md §2.4). `Surface.custom`: x = wrap (padrão 0,5), y = translucidez (padrão
// 0,6), z = força do especular (padrão 0,3); usa `Surface.thickness` como espessura (0 = 1).
// Componente 0 = padrão.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::standard_ambient;
import bevy_prism::shading::brdf::{PI, param, diffuse_color, f0, d_ggx, v_smith_ggx_correlated, f_schlick};

// Wrap lighting + translucidez por trás (com a sombra) + GGX atenuado.
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let wrap = param(s.custom.x, 0.5);
    let translucency = param(s.custom.y, 0.6);
    let spec_strength = param(s.custom.z, 0.3);
    let thickness = param(s.thickness, 1.0);
    let NdotL = dot(l.N, l.L);
    let diffuse = diffuse_color(s) * (1.0 / PI) * saturate((NdotL + wrap) / (1.0 + wrap));
    // Luz atravessando a folha: atrás dela, mais forte quanto mais fina.
    let back = s.base_color * (1.0 / PI) * saturate(-NdotL) * translucency / thickness;
    // Especular GGX só na face iluminada.
    let H = normalize(l.L + l.V);
    let NdotV = max(dot(l.N, l.V), 0.0001);
    let NdotLc = saturate(NdotL);
    let NdotH = saturate(dot(l.N, H));
    let LdotH = saturate(dot(l.L, H));
    let roughness = max(s.roughness * s.roughness, 0.089 * 0.089);
    let spec = d_ggx(roughness, NdotH) * v_smith_ggx_correlated(roughness, NdotV, NdotLc)
        * f_schlick(f0(s), LdotH) * NdotLc * spec_strength;
    return (diffuse + back + spec) * l.radiance * l.shadow;
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s);
}
