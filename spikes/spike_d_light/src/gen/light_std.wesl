// bevy_prism::light_std — helper that reproduces the StandardMaterial BRDF for one light.
// Lives on the "compat" side (knows bevy_pbr 0.20 internals); the user only calls it.
// Ignores l.radiance (Bevy recomputes color/attenuation from the index) but applies l.shadow.

import bevy_pbr::render::{
    pbr_functions,
    pbr_lighting as lighting,
    pbr_lighting::LAYER_BASE,
};
import bevy_prism::light::{LightInput, LIGHT_KIND_POINT, LIGHT_KIND_SPOT};
import bevy_prism::surface::Surface;

fn standard(l: LightInput, s: Surface) -> vec3<f32> {
    let NdotV = max(dot(l.N, l.V), 0.0001);
    var li: lighting::LightingInput;
    li.layers[LAYER_BASE].NdotV = NdotV;
    li.layers[LAYER_BASE].N = l.N;
    li.layers[LAYER_BASE].R = reflect(-l.V, l.N);
    li.layers[LAYER_BASE].perceptual_roughness = s.roughness;
    li.layers[LAYER_BASE].roughness = lighting::perceptualRoughnessToRoughness(s.roughness);
    li.P = l.world_position;
    li.V = l.V;
    li.diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, 0.0, 0.0);
    li.metallic = s.metallic;
    li.F0_dielectric = pbr_functions::calculate_F0_dielectric(vec3<f32>(s.reflectance));
    li.F0_metallic = s.base_color;
    li.F_ab = lighting::F_AB(s.roughness, NdotV);

    var c: vec3<f32>;
    if l.kind == LIGHT_KIND_POINT {
        c = lighting::point_light(l.index, &li, true, true);
    } else if l.kind == LIGHT_KIND_SPOT {
        c = lighting::spot_light(l.index, &li, true);
    } else {
        c = lighting::directional_light(l.index, &li, true);
    }
    return c * l.shadow;
}
