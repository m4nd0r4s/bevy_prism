// bevy_prism::shading::brdf — termos de BRDF puros dos modelos prontos (docs/phase-5-design.md §2.4).
// Sem import do Bevy e sem bindings: o teste `shading_brdf` avalia estas funções num kernel e
// compara com a mesma conta na CPU.
import bevy_prism::surface::Surface;

const PI: f32 = 3.141592653589793;

// `Surface.custom[i]`, ou `fallback` quando o componente é 0 (não escrito).
fn param(v: f32, fallback: f32) -> f32 {
    return select(fallback, v, v != 0.0);
}

// Cor difusa (dielétrico): base × (1 − metallic).
fn diffuse_color(s: Surface) -> vec3<f32> {
    return s.base_color * (1.0 - s.metallic);
}

// F0 do StandardMaterial: 0,16 × reflectance² no dielétrico, a cor base no metal.
fn f0(s: Surface) -> vec3<f32> {
    return mix(vec3<f32>(0.16 * s.reflectance * s.reflectance), s.base_color, s.metallic);
}

// GGX (Trowbridge-Reitz), α = roughness².
fn d_ggx(roughness: f32, NdotH: f32) -> f32 {
    let a = NdotH * roughness;
    let k = roughness / (1.0 - NdotH * NdotH + a * a);
    return k * k * (1.0 / PI);
}

// Smith GGX correlacionado (Heitz 2014).
fn v_smith_ggx_correlated(roughness: f32, NdotV: f32, NdotL: f32) -> f32 {
    let a2 = roughness * roughness;
    let lambda_v = NdotL * sqrt((NdotV - a2 * NdotV) * NdotV + a2);
    let lambda_l = NdotV * sqrt((NdotL - a2 * NdotL) * NdotL + a2);
    return 0.5 / (lambda_v + lambda_l);
}

fn f_schlick(f0: vec3<f32>, VdotH: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - VdotH, 5.0);
}

// Distribuição de Charlie (Estevez & Kulla 2017), α = sheen_roughness².
fn d_charlie(sheen_roughness: f32, NdotH: f32) -> f32 {
    let alpha = max(sheen_roughness * sheen_roughness, 0.0001);
    let inv_alpha = 1.0 / alpha;
    let sin2h = max(1.0 - NdotH * NdotH, 0.0078125);
    return (2.0 + inv_alpha) * pow(sin2h, inv_alpha * 0.5) / (2.0 * PI);
}

// Visibilidade de Neubelt & Pettineo (2013) para o sheen.
fn v_neubelt(NdotV: f32, NdotL: f32) -> f32 {
    return saturate(1.0 / (4.0 * (NdotL + NdotV - NdotL * NdotV)));
}

// Degraus de N·L ∈ [0, 1] em `bands` níveis, com a transição suavizada em `soft` (fração do
// degrau) no topo de cada intervalo: contínua e igual a 1 em N·L = 1.
fn toon_steps(x01: f32, bands: f32, soft: f32) -> f32 {
    let x = saturate(x01) * bands;
    let w = clamp(soft, 0.0001, 1.0);
    return (floor(x) + smoothstep(1.0 - w, 1.0, fract(x))) / bands;
}
