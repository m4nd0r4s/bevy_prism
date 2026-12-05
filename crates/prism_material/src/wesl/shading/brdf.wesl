// bevy_prism::shading::brdf — pure BRDF terms of the built-in shading models (docs/phase-5-design.md §2.4).
// No Bevy imports and no bindings: the `shading_brdf` test evaluates these functions in a kernel and
// compares them with the same computation on the CPU.
import bevy_prism::surface::Surface;

const PI: f32 = 3.141592653589793;

/// `Surface.custom[i]`, or `fallback` when the component is 0 (not written).
/// @node(category = "Lighting", name = "Custom Parameter", keywords = "surface custom, fallback")
/// @stage(light)
fn param(v: f32, fallback: f32) -> f32 {
    return select(fallback, v, v != 0.0);
}

/// Diffuse color (dielectric): base × (1 − metallic).
/// @node(category = "Lighting", name = "Diffuse Color", keywords = "metallic, base color")
/// @stage(light)
fn diffuse_color(s: Surface) -> vec3<f32> {
    return s.base_color * (1.0 - s.metallic);
}

/// StandardMaterial's F0: 0.16 × reflectance² for dielectrics, the base color for metals.
/// @node(category = "Lighting", name = "F0", keywords = "reflectance, base reflectivity")
/// @stage(light)
fn f0(s: Surface) -> vec3<f32> {
    return mix(vec3<f32>(0.16 * s.reflectance * s.reflectance), s.base_color, s.metallic);
}

/// GGX (Trowbridge-Reitz), α = roughness².
/// @node(category = "Lighting", name = "GGX Distribution", keywords = "specular, brdf, normal distribution")
/// @stage(light)
fn d_ggx(roughness: f32, NdotH: f32) -> f32 {
    let a = NdotH * roughness;
    let k = roughness / (1.0 - NdotH * NdotH + a * a);
    return k * k * (1.0 / PI);
}

/// Height-correlated Smith GGX (Heitz 2014).
/// @node(category = "Lighting", name = "Smith GGX Visibility", keywords = "specular, brdf, geometry")
/// @stage(light)
fn v_smith_ggx_correlated(roughness: f32, NdotV: f32, NdotL: f32) -> f32 {
    let a2 = roughness * roughness;
    let lambda_v = NdotL * sqrt((NdotV - a2 * NdotV) * NdotV + a2);
    let lambda_l = NdotV * sqrt((NdotL - a2 * NdotL) * NdotL + a2);
    return 0.5 / (lambda_v + lambda_l);
}

/// @node(category = "Lighting", name = "Schlick Fresnel", keywords = "specular, brdf")
/// @stage(light)
fn f_schlick(f0: vec3<f32>, VdotH: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - VdotH, 5.0);
}

/// Charlie distribution (Estevez & Kulla 2017), α = sheen_roughness².
/// @node(category = "Lighting", name = "Charlie Distribution", keywords = "sheen, cloth, brdf")
/// @stage(light)
fn d_charlie(sheen_roughness: f32, NdotH: f32) -> f32 {
    let alpha = max(sheen_roughness * sheen_roughness, 0.0001);
    let inv_alpha = 1.0 / alpha;
    let sin2h = max(1.0 - NdotH * NdotH, 0.0078125);
    return (2.0 + inv_alpha) * pow(sin2h, inv_alpha * 0.5) / (2.0 * PI);
}

/// Neubelt & Pettineo (2013) visibility for the sheen.
/// @node(category = "Lighting", name = "Neubelt Visibility", keywords = "sheen, cloth, brdf")
/// @stage(light)
fn v_neubelt(NdotV: f32, NdotL: f32) -> f32 {
    return saturate(1.0 / (4.0 * (NdotL + NdotV - NdotL * NdotV)));
}

/// Steps of N·L ∈ [0, 1] in `bands` levels, with the transition smoothed over `soft` (fraction of
/// a step) at the top of each interval: continuous and equal to 1 at N·L = 1.
/// @node(category = "Lighting", name = "Toon Steps", keywords = "cel shading, bands, ramp")
/// @param(bands, range = 1..8, default = 3.0)
/// @param(soft, range = 0..1, default = 0.05)
/// @stage(light)
fn toon_steps(x01: f32, bands: f32, soft: f32) -> f32 {
    let x = saturate(x01) * bands;
    let w = clamp(soft, 0.0001, 1.0);
    return (floor(x) + smoothstep(1.0 - w, 1.0, fract(x))) / bands;
}

// ---- `Surface.custom` packing (the graph's way to set a built-in model's parameters) ----------
// A component of 0 means "the model's default" in `Surface.custom`, so these nodes write a tiny
// value (1e-6) where the author typed 0: a term set to 0 is off, not the default.

/// Packs the parameters of the `Toon` model into `Surface.custom` (connect it to
/// `SurfaceOutput.custom`): `bands` steps of N·L, the size of the hard highlight (in 1 − N·H), the
/// strength of the rim on the directional light, and the softness of the band edges (a fraction of
/// a step). A value of 0 turns the term off.
/// @node(category = "Lighting", name = "Toon Parameters", keywords = "cel shading, model, custom, pack")
/// @param(bands, range = 1..8, default = 3.0)
/// @param(size, range = 0..0.2, default = 0.04)
/// @param(rim, range = 0..1, default = 0.5)
/// @param(soft, range = 0..0.5, default = 0.08)
fn toon_params(bands: f32, size: f32, rim: f32, soft: f32) -> vec4<f32> {
    let p = vec4<f32>(bands, size, rim, soft);
    return select(p, vec4<f32>(1e-6), p == vec4<f32>(0.0));
}

/// Packs the parameters of the `Foliage` model into `Surface.custom` (connect it to
/// `SurfaceOutput.custom`): the wrap of the diffuse light, the translucency (the light through
/// the leaf, divided by `Surface.thickness`) and the strength of the specular. A value of 0 turns
/// the term off.
/// @node(category = "Lighting", name = "Foliage Parameters", keywords = "leaves, translucency, model, custom, pack")
/// @param(wrap, range = 0..1, default = 0.5)
/// @param(translucency, range = 0..2, default = 0.6)
/// @param(specular, range = 0..1, default = 0.3)
fn foliage_params(wrap: f32, translucency: f32, specular: f32) -> vec4<f32> {
    let p = vec3<f32>(wrap, translucency, specular);
    return vec4<f32>(select(p, vec3<f32>(1e-6), p == vec3<f32>(0.0)), 0.0);
}

/// Packs the parameters of the `Cloth` model into `Surface.custom` (connect it to
/// `SurfaceOutput.custom`): the color of the sheen and its roughness. Leave `custom` unconnected
/// for the model's defaults (the square root of the base color, roughness 0.5). A value of 0 turns
/// the term off.
/// @node(category = "Lighting", name = "Cloth Parameters", keywords = "velvet, sheen, model, custom, pack")
/// @param(sheen, ui = "color", default = (0.5, 0.5, 0.5))
/// @param(roughness, range = 0.07..1, default = 0.5)
fn cloth_params(sheen: vec3<f32>, roughness: f32) -> vec4<f32> {
    let p = vec4<f32>(sheen, roughness);
    return select(p, vec4<f32>(1e-6), p == vec4<f32>(0.0));
}
