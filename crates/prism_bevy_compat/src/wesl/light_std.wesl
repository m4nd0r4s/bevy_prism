// bevy_prism::light_std — compat-side lighting helpers (docs/phase-5-design.md §2.2).
// Registered as `embedded://bevy_prism/light_std.wesl` by `prism_material`. Imports
// bevy_pbr 0.20.1 (changes with Bevy); the user only calls the functions, with the light@1 types.
// Origin: spike P5b (prism-0cz.34), 0/255 against StandardMaterial.

import bevy_pbr::render::{
    pbr_functions,
    pbr_lighting as lighting,
    pbr_lighting::LAYER_BASE,
    pbr_ambient,
    mesh_view_bindings as view_bindings,
    clustered_forward as clustering,
};
@if(ENVIRONMENT_MAP)
import bevy_pbr::light_probe::environment_map;
@if(IRRADIANCE_VOLUME)
import bevy_pbr::light_probe::irradiance_volume;
import bevy_prism::light::{LightInput, AmbientInput, LIGHT_KIND_POINT, LIGHT_KIND_SPOT, LIGHT_KIND_RECT};
import bevy_prism::surface::Surface;

const PI: f32 = 3.141592653589793;

// Bevy's LightingInput for a fragment (base layer; no clearcoat/anisotropy).
fn lighting_input(N: vec3<f32>, V: vec3<f32>, P: vec3<f32>, s: Surface) -> lighting::LightingInput {
    let NdotV = max(dot(N, V), 0.0001);
    var li: lighting::LightingInput;
    li.layers[LAYER_BASE].NdotV = NdotV;
    li.layers[LAYER_BASE].N = N;
    li.layers[LAYER_BASE].R = reflect(-V, N);
    li.layers[LAYER_BASE].perceptual_roughness = s.roughness;
    li.layers[LAYER_BASE].roughness = lighting::perceptualRoughnessToRoughness(s.roughness);
    li.P = P;
    li.V = V;
    li.diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, s.transmission, s.subsurface);
    li.metallic = s.metallic;
    li.F0_dielectric = pbr_functions::calculate_F0_dielectric(vec3<f32>(s.reflectance));
    li.F0_metallic = s.base_color;
    li.F_ab = lighting::F_AB(s.roughness, NdotV);
    return li;
}

// What Bevy returns for light `l` (BRDF × color × attenuation × N·L, without the shadow).
fn bevy_light(l: LightInput, li: ptr<function, lighting::LightingInput>, enable_diffuse: bool) -> vec3<f32> {
    var c = vec3<f32>(0.0);
    if l.kind == LIGHT_KIND_POINT {
        c = lighting::point_light(l.index, li, enable_diffuse, true);
    } else if l.kind == LIGHT_KIND_SPOT {
        c = lighting::spot_light(l.index, li, enable_diffuse);
    } else if l.kind == LIGHT_KIND_RECT {
        @if(AREA_LIGHT_LUTS && AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3) {
            var rl = lighting::unpack_clustered_rect_light(l.index);
            c = lighting::rect_light(&rl, li, enable_diffuse);
        }
        @if(AREA_LIGHT_LUTS && !AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3) {
            var rl = view_bindings::lights.rect_lights[l.index];
            c = lighting::rect_light(&rl, li, enable_diffuse);
        }
    } else {
        c = lighting::directional_light(l.index, li, enable_diffuse);
    }
    return c;
}

/// StandardMaterial BRDF for one light (with l.shadow). Rect lights via the exact LTC (by `index`).
/// @node(category = "Lighting", name = "Standard Light", keywords = "pbr, bevy, brdf")
/// @stage(light)
fn standard(l: LightInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(l.N, l.V, l.world_position, s);
    return bevy_light(l, &li, true) * l.shadow;
}

/// Only the diffuse part of `standard` (Burley; rect: LTC-integrated Lambert, like Bevy), with l.shadow.
/// @node(category = "Lighting", name = "Standard Diffuse", keywords = "pbr, bevy, brdf, burley")
/// @stage(light)
fn standard_diffuse(l: LightInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(l.N, l.V, l.world_position, s);
    let full = bevy_light(l, &li, true);
    let spec = bevy_light(l, &li, false);
    return (full - spec) * l.shadow;
}

/// Lambert diffuse with the LightInput radiance: diffuse_color / π × radiance × N·L × shadow.
/// @node(category = "Lighting", name = "Lambert Diffuse", keywords = "diffuse, matte")
/// @stage(light)
fn lambert(l: LightInput, s: Surface) -> vec3<f32> {
    let diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, s.transmission, s.subsurface);
    let NdotL = saturate(dot(l.N, l.L));
    return diffuse_color * (1.0 / PI) * l.radiance * NdotL * l.shadow;
}

/// Half-Lambert (Valve): (N·L × 0.5 + 0.5)² instead of N·L; lights the back side.
/// @node(category = "Lighting", name = "Half Lambert", keywords = "diffuse, wrap, valve")
/// @stage(light)
fn half_lambert(l: LightInput, s: Surface) -> vec3<f32> {
    let diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, s.transmission, s.subsurface);
    let h = dot(l.N, l.L) * 0.5 + 0.5;
    return diffuse_color * (1.0 / PI) * l.radiance * (h * h) * l.shadow;
}

/// Only the specular lobe of `standard` (GGX + height-correlated Smith + Fresnel with
/// multiscatter), with the LightInput radiance: spec × radiance × N·L × shadow.
/// @node(category = "Lighting", name = "GGX Specular", keywords = "highlight, brdf")
/// @stage(light)
fn specular_ggx(l: LightInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(l.N, l.V, l.world_position, s);
    var d = lighting::derive_lighting_input(l.N, l.V, l.L);
    let spec = lighting::specular(&li, &d, li.layers[LAYER_BASE].roughness, 1.0);
    return spec * l.radiance * d.NdotL * l.shadow;
}

/// Schlick Fresnel with f90 = 1.
/// @node(category = "Lighting", name = "Fresnel Schlick", keywords = "reflectance, rim")
/// @stage(light)
fn fresnel_schlick(f0: vec3<f32>, VdotH: f32) -> vec3<f32> {
    return lighting::F_Schlick_vec(f0, 1.0, VdotH);
}

/// The indirect part of apply_pbr_lighting (pbr_functions.wesl:683-760, no lightmap): irradiance
/// volume > env map (specular is left to SSR when it applies to the roughness) and ambient.
/// @node(category = "Lighting", name = "Standard Ambient", keywords = "pbr, bevy, environment, indirect")
/// @stage(ambient)
fn standard_ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(a.N, a.V, a.world_position, s);
    let NdotV = li.layers[LAYER_BASE].NdotV;
    let diffuse_color = li.diffuse_color;
    let F0 = pbr_functions::calculate_F0(s.base_color, s.metallic, vec3<f32>(s.reflectance));
    let wp = vec4<f32>(a.world_position, 1.0);

    // The fragment's cluster: AmbientInput has no frag_coord; the pixel center comes from
    // screen_uv (it never lands on a cluster boundary).
    let frag_xy = a.screen_uv * view_bindings::view.viewport.zw + view_bindings::view.viewport.xy;
    let is_orthographic = view_bindings::view.clip_from_view[3].w == 1.0;
    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z
    ), wp);
    let cluster_index = clustering::view_fragment_cluster_index(frag_xy, view_z, is_orthographic);
    var ranges = clustering::unpack_clusterable_object_index_ranges(cluster_index);

    var indirect = vec3<f32>(0.0);
    var found_diffuse_indirect = false;

    @if(IRRADIANCE_VOLUME) {
        if !found_diffuse_indirect {
            let ivl = irradiance_volume::irradiance_volume_light(a.world_position, a.N, &ranges);
            indirect += ivl * diffuse_color * a.diffuse_occlusion;
            found_diffuse_indirect = true;
        }
    }

    @if(ENVIRONMENT_MAP) {
        @if(SCREEN_SPACE_REFLECTIONS)
        let use_ssr = s.roughness <= view_bindings::ssr_settings.max_perceptual_roughness
            && s.roughness >= view_bindings::ssr_settings.min_perceptual_roughness;
        @else
        let use_ssr = false;
        let env = environment_map::environment_map_light(&li, &ranges, found_diffuse_indirect);
        indirect += env.diffuse * a.diffuse_occlusion;
        if !use_ssr {
            indirect += env.specular * a.specular_occlusion;
        }
    }

    indirect += pbr_ambient::ambient_light(wp, a.N, a.V, NdotV, diffuse_color, F0, s.roughness, a.diffuse_occlusion);
    return indirect;
}
