// USER module: surface@1 + light@1. Imports nothing from bevy_pbr.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, LIGHT_KIND_DIRECTIONAL};
import bevy_prism::light_std::standard;
import prism_generated::ref_mat::params;

const PI: f32 = 3.141592653589793;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = params.base_color.rgb;
    s.alpha = params.base_color.a;
    s.metallic = params.metallic;
    s.roughness = params.roughness;
    s.reflectance = params.reflectance;
    s.emissive = params.emissive.rgb;
    return s;
}

// Called once per direct light. Returns radiance (before exposure).
//   mode 0: StandardMaterial BRDF (validates the loop against StandardMaterial)
//   mode 1: same but ignores the shadow (control: must differ)
//   mode 2: toon — 2 diffuse bands per light (shadow counts as the dark side) + hard highlight + rim
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    if params.mode == 0u {
        return standard(l, s);
    }
    if params.mode == 1u {
        var l2 = l;
        l2.shadow = 1.0;
        return standard(l2, s);
    }
    // binarized shadow: PCF returns intermediate values that, multiplied before the
    // bands, create "facets" (acne) on lit surfaces.
    let ndotl = max(dot(l.N, l.L), 0.0) * step(0.5, l.shadow);
    // two bands (shadow / light) with a short anti-aliased edge
    let band = mix(0.25, 1.0, smoothstep(0.28, 0.32, ndotl));
    let H = normalize(l.L + l.V);
    let spec = step(0.985, dot(l.N, H)) * step(0.5, l.shadow);
    var c = s.base_color / PI * band + vec3<f32>(spec * 0.6);
    // rim only for the directional light, to avoid doubling the outline
    if l.kind == LIGHT_KIND_DIRECTIONAL {
        let rim = smoothstep(0.62, 0.68, 1.0 - max(dot(l.N, l.V), 0.0)) * step(0.1, ndotl);
        c += s.base_color * rim * 0.25;
    }
    return c * l.radiance;
}
