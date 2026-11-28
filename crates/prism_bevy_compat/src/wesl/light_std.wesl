// bevy_prism::light_std — helpers de luz do lado compat (docs/phase-5-design.md §2.2).
// Registrado como `embedded://bevy_prism/light_std.wesl` pelo `prism_material`. Importa o
// bevy_pbr 0.20.1 (muda com o Bevy); o usuário só chama as funções, com os tipos do light@1.
// Origem: spike P5b (prism-0cz.34), 0/255 contra o StandardMaterial.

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

// O LightingInput do Bevy para um fragmento (camada base; sem clearcoat/anisotropia).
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

// O que o Bevy devolve para a luz `l` (BRDF × cor × atenuação × N·L, sem a sombra).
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

// BRDF do StandardMaterial para uma luz (com l.shadow). Rect pelo LTC exato (pelo `index`).
fn standard(l: LightInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(l.N, l.V, l.world_position, s);
    return bevy_light(l, &li, true) * l.shadow;
}

// Só o difuso do `standard` (Burley; rect: Lambert integrado por LTC, como o Bevy), com l.shadow.
fn standard_diffuse(l: LightInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(l.N, l.V, l.world_position, s);
    let full = bevy_light(l, &li, true);
    let spec = bevy_light(l, &li, false);
    return (full - spec) * l.shadow;
}

// Difuso de Lambert com a radiância do LightInput: cor_difusa / π × radiance × N·L × sombra.
fn lambert(l: LightInput, s: Surface) -> vec3<f32> {
    let diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, s.transmission, s.subsurface);
    let NdotL = saturate(dot(l.N, l.L));
    return diffuse_color * (1.0 / PI) * l.radiance * NdotL * l.shadow;
}

// Half-Lambert (Valve): (N·L × 0,5 + 0,5)² no lugar de N·L; ilumina o lado de trás.
fn half_lambert(l: LightInput, s: Surface) -> vec3<f32> {
    let diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, s.transmission, s.subsurface);
    let h = dot(l.N, l.L) * 0.5 + 0.5;
    return diffuse_color * (1.0 / PI) * l.radiance * (h * h) * l.shadow;
}

// Só o lóbulo especular do `standard` (GGX + Smith correlacionado + Fresnel com multiscatter),
// com a radiância do LightInput: spec × radiance × N·L × sombra.
fn specular_ggx(l: LightInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(l.N, l.V, l.world_position, s);
    var d = lighting::derive_lighting_input(l.N, l.V, l.L);
    let spec = lighting::specular(&li, &d, li.layers[LAYER_BASE].roughness, 1.0);
    return spec * l.radiance * d.NdotL * l.shadow;
}

// Fresnel de Schlick com f90 = 1.
fn fresnel_schlick(f0: vec3<f32>, VdotH: f32) -> vec3<f32> {
    return lighting::F_Schlick_vec(f0, 1.0, VdotH);
}

// O indireto do apply_pbr_lighting (pbr_functions.wesl:683-760, sem lightmap): irradiance volume >
// env map (o especular fica com o SSR quando ele vale para a rugosidade) e o ambiente.
fn standard_ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    var li = lighting_input(a.N, a.V, a.world_position, s);
    let NdotV = li.layers[LAYER_BASE].NdotV;
    let diffuse_color = li.diffuse_color;
    let F0 = pbr_functions::calculate_F0(s.base_color, s.metallic, vec3<f32>(s.reflectance));
    let wp = vec4<f32>(a.world_position, 1.0);

    // Cluster do fragmento: o AmbientInput não tem frag_coord; o centro do pixel sai do screen_uv
    // (nunca cai numa fronteira de cluster).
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
