// bevy_prism::shading::foliage — built-in `Foliage` model (#[material(model = Foliage)],
// docs/phase-5-design.md §2.4). `Surface.custom`: x = wrap (default 0.5), y = translucency (default
// 0.6), z = specular strength (default 0.3); uses `Surface.thickness` as the thickness (0 = 1).
// Component 0 = default.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::standard_ambient;
import bevy_prism::shading::brdf::{PI, param, diffuse_color, f0, d_ggx, v_smith_ggx_correlated, f_schlick};

/// Wrap lighting + back translucency (with the shadow) + attenuated GGX.
/// @node(category = "Lighting", name = "Foliage Light", keywords = "leaves, translucency, model")
/// @stage(light)
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let wrap = param(s.custom.x, 0.5);
    let translucency = param(s.custom.y, 0.6);
    let spec_strength = param(s.custom.z, 0.3);
    let thickness = param(s.thickness, 1.0);
    let NdotL = dot(l.N, l.L);
    let diffuse = diffuse_color(s) * (1.0 / PI) * saturate((NdotL + wrap) / (1.0 + wrap));
    // Light passing through the leaf: behind it, stronger the thinner it is.
    let back = s.base_color * (1.0 / PI) * saturate(-NdotL) * translucency / thickness;
    // GGX specular only on the lit side.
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

/// @node(category = "Lighting", name = "Foliage Ambient", keywords = "leaves, model")
/// @stage(ambient)
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s);
}
