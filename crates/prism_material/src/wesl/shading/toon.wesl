// bevy_prism::shading::toon — built-in `Toon` model (#[material(model = Toon)], docs/phase-5-design.md §2.4).
// `Surface.custom`: x = bands (default 3), y = highlight size in 1 − N·H (default 0.04),
// z = rim strength (default 0.5), w = softness of the band edges, as a fraction of a step
// (default 0.08). Component 0 = default.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput, LIGHT_KIND_DIRECTIONAL};
import bevy_prism::light_std::standard_ambient;
import bevy_prism::shading::brdf::{PI, param, diffuse_color, f0, toon_steps};

/// Stepped diffuse, binarized shadow, hard highlight and rim (directional light only).
/// @node(category = "Lighting", name = "Toon Light", keywords = "cel shading, model")
/// @stage(light)
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let bands = max(round(param(s.custom.x, 3.0)), 1.0);
    let highlight = param(s.custom.y, 0.04);
    let rim_strength = param(s.custom.z, 0.5);
    let soft = param(s.custom.w, 0.08);
    let shadow = step(0.5, l.shadow);
    let NdotL = dot(l.N, l.L);
    let lit = toon_steps(NdotL, bands, soft) * shadow;
    var c = diffuse_color(s) * (1.0 / PI) * lit;
    // Hard highlight: N·H above 1 − size, with the material's specular color.
    let H = normalize(l.L + l.V);
    let NdotH = dot(l.N, H);
    let spec = step(1.0 - highlight, NdotH) * step(0.0, NdotL) * shadow;
    c += f0(s) * spec * (4.0 / PI);
    // Rim: the silhouette edge facing the directional light.
    if l.kind == LIGHT_KIND_DIRECTIONAL {
        let fresnel = 1.0 - saturate(dot(l.N, l.V));
        let rim = step(0.7, fresnel) * step(0.0, NdotL) * rim_strength * shadow;
        c += s.base_color * rim * (1.0 / PI);
    }
    return c * l.radiance;
}

/// StandardMaterial's indirect light in 2 levels: the ambient color seen from above, in full where
/// the fragment's ambient exceeds half of it, and at half elsewhere.
/// @node(category = "Lighting", name = "Toon Ambient", keywords = "cel shading, model")
/// @stage(ambient)
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    let amb = standard_ambient(a, s);
    var up = a;
    up.N = vec3<f32>(0.0, 1.0, 0.0);
    let flat_color = standard_ambient(up, s);
    let w = vec3<f32>(0.2126, 0.7152, 0.0722);
    let lit = dot(amb, w) >= 0.5 * dot(flat_color, w);
    return flat_color * select(0.5, 1.0, lit);
}
