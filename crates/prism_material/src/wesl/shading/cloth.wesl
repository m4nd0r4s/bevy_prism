// bevy_prism::shading::cloth — built-in `Cloth` model (#[material(model = Cloth)],
// docs/phase-5-design.md §2.4). Charlie sheen (Estevez & Kulla 2017) with Neubelt visibility
// + Lambert (Bevy 0.20.1 has no sheen). `Surface.custom`: rgb = sheen color (default
// √base_color), w = sheen roughness (default 0.5). Component 0 = default.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::standard_ambient;
import bevy_prism::shading::brdf::{PI, param, diffuse_color, d_charlie, v_neubelt};

/// @node(category = "Lighting", name = "Sheen Color", keywords = "cloth, velvet")
/// @stage(light)
fn sheen_color(s: Surface) -> vec3<f32> {
    let d = sqrt(max(s.base_color, vec3<f32>(0.0)));
    return vec3<f32>(param(s.custom.x, d.x), param(s.custom.y, d.y), param(s.custom.z, d.z));
}

/// @node(category = "Lighting", name = "Sheen Roughness", keywords = "cloth, velvet")
/// @stage(light)
fn sheen_roughness(s: Surface) -> f32 {
    return clamp(param(s.custom.w, 0.5), 0.07, 1.0);
}

/// @node(category = "Lighting", name = "Cloth Light", keywords = "velvet, sheen, model")
/// @stage(light)
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let NdotL = saturate(dot(l.N, l.L));
    let NdotV = max(dot(l.N, l.V), 0.0001);
    let H = normalize(l.L + l.V);
    let NdotH = saturate(dot(l.N, H));
    let sheen = sheen_color(s) * d_charlie(sheen_roughness(s), NdotH) * v_neubelt(NdotV, NdotL);
    let diffuse = diffuse_color(s) * (1.0 / PI);
    return (diffuse + sheen) * l.radiance * NdotL * l.shadow;
}

/// StandardMaterial's indirect light + an approximate sheen: the diffuse irradiance (ambient of a
/// white material) × sheen color × 0.15 × (1 − roughness/2) (the Charlie integral with Neubelt
/// lies between ~0.08 and ~0.2; Filament, "Cloth model").
/// @node(category = "Lighting", name = "Cloth Ambient", keywords = "velvet, sheen, model")
/// @stage(ambient)
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    var white = s;
    white.base_color = vec3<f32>(1.0);
    white.metallic = 0.0;
    let irradiance = standard_ambient(a, white);
    let dfg = 0.15 * (1.0 - 0.5 * sheen_roughness(s));
    return standard_ambient(a, s) + sheen_color(s) * irradiance * dfg;
}
