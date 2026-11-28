// bevy_prism::shading::toon — modelo pronto `Toon` (#[material(model = Toon)], docs/phase-5-design.md §2.4).
// `Surface.custom`: x = bandas (padrão 3), y = tamanho do highlight em 1 − N·H (padrão 0,04),
// z = força do rim (padrão 0,5), w = suavidade da aresta das bandas, em fração do degrau
// (padrão 0,08). Componente 0 = padrão.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput, LIGHT_KIND_DIRECTIONAL};
import bevy_prism::light_std::standard_ambient;
import bevy_prism::shading::brdf::{PI, param, diffuse_color, f0, toon_steps};

// Difuso em degraus, sombra binarizada, highlight duro e rim (só na direcional).
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let bands = max(round(param(s.custom.x, 3.0)), 1.0);
    let highlight = param(s.custom.y, 0.04);
    let rim_strength = param(s.custom.z, 0.5);
    let soft = param(s.custom.w, 0.08);
    let shadow = step(0.5, l.shadow);
    let NdotL = dot(l.N, l.L);
    let lit = toon_steps(NdotL, bands, soft) * shadow;
    var c = diffuse_color(s) * (1.0 / PI) * lit;
    // Highlight duro: N·H acima de 1 − tamanho, com a cor especular do material.
    let H = normalize(l.L + l.V);
    let NdotH = dot(l.N, H);
    let spec = step(1.0 - highlight, NdotH) * step(0.0, NdotL) * shadow;
    c += f0(s) * spec * (4.0 / PI);
    // Rim: borda da silhueta voltada para a direcional.
    if l.kind == LIGHT_KIND_DIRECTIONAL {
        let fresnel = 1.0 - saturate(dot(l.N, l.V));
        let rim = step(0.7, fresnel) * step(0.0, NdotL) * rim_strength * shadow;
        c += s.base_color * rim * (1.0 / PI);
    }
    return c * l.radiance;
}

// O indireto do StandardMaterial em 2 níveis: a cor do ambiente visto de cima, inteira onde o
// ambiente do fragmento passa da metade dela e pela metade no resto.
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    let amb = standard_ambient(a, s);
    var up = a;
    up.N = vec3<f32>(0.0, 1.0, 0.0);
    let flat_color = standard_ambient(up, s);
    let w = vec3<f32>(0.2126, 0.7152, 0.0722);
    let lit = dot(amb, w) >= 0.5 * dot(flat_color, w);
    return flat_color * select(0.5, 1.0, lit);
}
