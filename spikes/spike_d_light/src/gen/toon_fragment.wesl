// GERADO pelo Prism (escrito à mão no spike D): fragment forward de um material com
// `light()` do utilizador. Opção (a): o template re-implementa o loop de luzes directas
// do apply_pbr_lighting (pbr_functions.wesl:~478-640) só com funções públicas do bevy_pbr
// (clustering, shadows, getDistanceAttenuation, view bindings) e chama light() por luz.
// O resto (ambiente, emissivo, exposição, fog, tonemapping) segue o caminho do Bevy.
// Registado como "prism_gen/toon_fragment.wesl" para poder importar package::materials::*.

import bevy_pbr::render::{
    pbr_types,
    pbr_functions,
    pbr_functions::main_pass_post_lighting_processing,
    pbr_lighting::getDistanceAttenuation,
    pbr_ambient as ambient,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    clustered_forward as clustering,
    shadows,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    forward_io::{VertexOutput, FragmentOutput},
};
import bevy_prism::compat;
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, LIGHT_KIND_DIRECTIONAL, LIGHT_KIND_POINT, LIGHT_KIND_SPOT};
import package::materials::toon;
import prism_generated::ref_mat::params;

fn direct_light(p: pbr_types::PbrInput, s: Surface) -> vec3<f32> {
    var acc = vec3<f32>(0.0);
    let receiver = (p.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;

    var l: LightInput;
    l.N = p.N;
    l.V = p.V;
    l.world_position = p.world_position.xyz;

    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z
    ), p.world_position);
    let cluster_index = clustering::view_fragment_cluster_index(p.frag_coord.xy, view_z, p.is_orthographic);
    let ranges = clustering::unpack_clusterable_object_index_ranges(cluster_index);

    // Point lights
    for (var i: u32 = ranges.first_point_light_index_offset; i < ranges.first_spot_light_index_offset; i = i + 1u) {
        let id = clustering::get_clusterable_object_id(i);
        let light = &view_bindings::clustered_lights.data[id];
        let to_light = (*light).position_radius.xyz - p.world_position.xyz;
        let d2 = dot(to_light, to_light);
        l.kind = LIGHT_KIND_POINT;
        l.index = id;
        l.L = normalize(to_light);
        l.radiance = (*light).color_inverse_square_range.rgb
            * getDistanceAttenuation(d2, (*light).color_inverse_square_range.w);
        l.shadow = 1.0;
        if receiver && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            l.shadow = shadows::fetch_point_shadow(id, p.world_position, p.world_normal, p.frag_coord.xy);
        }
        acc += toon::light(l, s);
    }

    // Spot lights (mesma atenuação de cone que pbr_lighting::spot_light)
    for (var i: u32 = ranges.first_spot_light_index_offset; i < ranges.first_rect_light_index_offset; i = i + 1u) {
        let id = clustering::get_clusterable_object_id(i);
        let light = &view_bindings::clustered_lights.data[id];
        let to_light = (*light).position_radius.xyz - p.world_position.xyz;
        let d2 = dot(to_light, to_light);
        var spot_dir = vec3<f32>((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
        spot_dir.y = sqrt(max(0.0, 1.0 - spot_dir.x * spot_dir.x - spot_dir.z * spot_dir.z));
        if ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
            spot_dir.y = -spot_dir.y;
        }
        let cd = dot(-spot_dir, normalize(to_light));
        let cone = saturate(cd * (*light).light_custom_data.z + (*light).light_custom_data.w);
        l.kind = LIGHT_KIND_SPOT;
        l.index = id;
        l.L = normalize(to_light);
        l.radiance = (*light).color_inverse_square_range.rgb
            * getDistanceAttenuation(d2, (*light).color_inverse_square_range.w) * cone * cone;
        l.shadow = 1.0;
        if receiver && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            l.shadow = shadows::fetch_spot_shadow(id, p.world_position, p.world_normal,
                (*light).shadow_map_near_z, p.frag_coord.xy);
        }
        acc += toon::light(l, s);
    }

    // Directional lights
    let n_dir = view_bindings::lights.n_directional_lights;
    for (var i: u32 = 0u; i < n_dir; i = i + 1u) {
        let light = &view_bindings::lights.directional_lights[i];
        l.kind = LIGHT_KIND_DIRECTIONAL;
        l.index = i;
        l.L = (*light).direction_to_light;
        l.radiance = (*light).color.rgb;
        l.shadow = 1.0;
        if receiver && ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            l.shadow = shadows::fetch_directional_shadow(i, p.world_position, p.world_normal, view_z, p.frag_coord.xy)
                * p.directional_shadow_factor;
        }
        acc += toon::light(l, s);
    }
    return acc;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let s = toon::surface(compat::surface_input(in, is_front));
    var p = compat::pbr_input_from_surface(in, is_front, s, params.flags, params.alpha_cutoff);
    p.material.base_color = pbr_functions::alpha_discard(p.material.flags, p.material.alpha_cutoff, p.material.base_color);

    let direct = direct_light(p, s);

    // Ambiente: igual ao apply_pbr_lighting sem env map / lightmap / irradiance volume.
    let NdotV = max(dot(p.N, p.V), 0.0001);
    let diffuse_color = pbr_functions::calculate_diffuse_color(s.base_color, s.metallic, 0.0, 0.0);
    let F0 = pbr_functions::calculate_F0(s.base_color, s.metallic, vec3<f32>(s.reflectance));
    let indirect = ambient::ambient_light(p.world_position, p.N, p.V, NdotV, diffuse_color, F0,
        s.roughness, p.diffuse_occlusion);

    var emissive = p.material.emissive.rgb * p.material.base_color.a;
    emissive = emissive * mix(1.0, view_bindings::view.exposure, p.material.emissive.a);

    var out: FragmentOutput;
    out.color = vec4<f32>(view_bindings::view.exposure * (direct + indirect) + emissive, p.material.base_color.a);
    out.color = main_pass_post_lighting_processing(p, out.color);
    return out;
}
