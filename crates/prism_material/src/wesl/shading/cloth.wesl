// bevy_prism::shading::cloth — modelo pronto `Cloth` (#[material(model = Cloth)],
// docs/phase-5-design.md §2.4). Sheen de Charlie (Estevez & Kulla 2017) com a visibilidade de
// Neubelt + Lambert (o Bevy 0.20.1 não tem sheen). `Surface.custom`: rgb = cor do sheen (padrão
// √base_color), w = rugosidade do sheen (padrão 0,5). Componente 0 = padrão.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::standard_ambient;
import bevy_prism::shading::brdf::{PI, param, diffuse_color, d_charlie, v_neubelt};

fn sheen_color(s: Surface) -> vec3<f32> {
    let d = sqrt(max(s.base_color, vec3<f32>(0.0)));
    return vec3<f32>(param(s.custom.x, d.x), param(s.custom.y, d.y), param(s.custom.z, d.z));
}

fn sheen_roughness(s: Surface) -> f32 {
    return clamp(param(s.custom.w, 0.5), 0.07, 1.0);
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let NdotL = saturate(dot(l.N, l.L));
    let NdotV = max(dot(l.N, l.V), 0.0001);
    let H = normalize(l.L + l.V);
    let NdotH = saturate(dot(l.N, H));
    let sheen = sheen_color(s) * d_charlie(sheen_roughness(s), NdotH) * v_neubelt(NdotV, NdotL);
    let diffuse = diffuse_color(s) * (1.0 / PI);
    return (diffuse + sheen) * l.radiance * NdotL * l.shadow;
}

// O indireto do StandardMaterial + um sheen aproximado: a irradiância difusa (ambiente de um
// material branco) × cor do sheen × 0,15 × (1 − rugosidade/2) (a integral do Charlie com Neubelt
// fica entre ~0,08 e ~0,2; Filament, "Cloth model").
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    var white = s;
    white.base_color = vec3<f32>(1.0);
    white.metallic = 0.0;
    let irradiance = standard_ambient(a, white);
    let dfg = 0.15 * (1.0 - 0.5 * sheen_roughness(s));
    return standard_ambient(a, s) + sheen_color(s) * irradiance * dfg;
}
