// bevy_prism::compat — the ONLY place that knows bevy_pbr 0.20 internals.
// (This would be `prism_bevy_compat`; it changes with every Bevy version, surface() does not.)

import bevy_pbr::render::{
    pbr_types,
    pbr_functions,
    pbr_fragment::pbr_input_from_vertex_output,
    mesh_bindings::mesh,
    mesh_view_bindings::view,
};
import bevy_render::globals::Globals;
import bevy_prism::surface::{SurfaceInput, Surface, NORMAL_SPACE_WORLD};

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::ssao::utils::ssao_multibounce;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::pbr_lighting::perceptualRoughnessToRoughness;

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::VertexOutput;
@else
import bevy_pbr::render::forward_io::VertexOutput;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::mesh_view_bindings::globals;

// `globals` has different bindings per pipeline: main pass = group(0) binding(11)
// (mesh_view_bindings), prepass/shadow = group(0) binding(1) (prepass/mod.rs), and bevy_pbr
// does not expose a WESL module for the latter. Prism declares it.
@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> prepass_globals: Globals;
fn time() -> f32 {
    @if(PREPASS_PIPELINE)
    return prepass_globals.time;
    @else
    return globals.time;
}

fn vertex_world_normal(in: VertexOutput) -> vec3<f32> {
    // In the depth-only prepass (and in the shadow pass) VertexOutput has no normal.
    @if(PREPASS_PIPELINE && !NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    return vec3<f32>(0.0, 1.0, 0.0);
    @else
    return in.world_normal;
}

fn vertex_world_tangent(in: VertexOutput) -> vec4<f32> {
    @if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS)
    return in.world_tangent;
    @elif(!PREPASS_PIPELINE && VERTEX_TANGENTS)
    return in.world_tangent;
    @else
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}

fn surface_input(in: VertexOutput, is_front: bool) -> SurfaceInput {
    var s: SurfaceInput;
    s.world_position = in.world_position.xyz;
    s.world_normal = normalize(vertex_world_normal(in));
    s.world_tangent = vertex_world_tangent(in);
    @if(VERTEX_UVS_A)
    s.uv = in.uv;
    @else
    s.uv = vec2<f32>(0.0);
    @if(VERTEX_UVS_B)
    s.uv_b = in.uv_b;
    @else
    s.uv_b = s.uv;
    @if(VERTEX_COLORS)
    s.color = in.color;
    @else
    s.color = vec4<f32>(1.0);
    let is_orthographic = view.clip_from_view[3].w == 1.0;
    s.view_dir = pbr_functions::calculate_view(in.world_position, is_orthographic);
    s.frag_coord = in.position;
    s.screen_uv = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    s.is_front_facing = is_front;
    s.instance_index = in.instance_index;
    s.time = time();
    return s;
}

// Final (world) normal from the Surface. Used in forward/deferred AND in the normal
// prepass — it must be identical in both, because with NormalPrepass + MSAA off Bevy
// reads the prepass normal in the main pass (LOAD_PREPASS_NORMALS).
fn surface_world_normal(in: VertexOutput, is_front: bool, s: Surface, flags: u32) -> vec3<f32> {
    let double_sided = (flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    let front = pbr_functions::winding_corrected_front_facing(mesh[in.instance_index].flags, is_front);
    let world_normal = pbr_functions::prepare_world_normal(vertex_world_normal(in), double_sided, front);
    if s.normal_space == NORMAL_SPACE_WORLD {
        return normalize(s.normal);
    }
    // tangent space: only if there are tangents; (0,0,1) = no perturbation.
    @if((PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS) || (!PREPASS_PIPELINE && VERTEX_TANGENTS)) {
        if any(s.normal != vec3<f32>(0.0, 0.0, 1.0)) {
            let TBN = pbr_functions::calculate_tbn_mikktspace(world_normal, vertex_world_tangent(in));
            // apply_normal_mapping expects the "texture" value in [0,1].
            return pbr_functions::apply_normal_mapping(flags, TBN, double_sided, front, s.normal * 0.5 + 0.5);
        }
    }
    return normalize(world_normal);
}

@if(!PREPASS_PIPELINE || DEFERRED_PREPASS)
fn pbr_input_from_surface(
    in: VertexOutput,
    is_front: bool,
    s: Surface,
    flags: u32,
    alpha_cutoff: f32,
) -> pbr_types::PbrInput {
    let double_sided = (flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    var p = pbr_input_from_vertex_output(in, is_front, double_sided);
    p.material.flags = flags;
    p.material.alpha_cutoff = alpha_cutoff;
    p.material.base_color = vec4<f32>(s.base_color, s.alpha);
    p.material.emissive = vec4<f32>(s.emissive, 0.0); // .a = emissive_exposure_weight
    p.material.metallic = s.metallic;
    p.material.perceptual_roughness = s.roughness;
    p.material.reflectance = vec3<f32>(s.reflectance);
    p.material.ior = s.ior;
    p.material.thickness = s.thickness;
    p.material.clearcoat = s.clearcoat;
    p.material.clearcoat_perceptual_roughness = s.clearcoat_roughness;
    p.material.anisotropy_strength = s.anisotropy;
    p.material.anisotropy_rotation = s.anisotropy_dir;

    // NdotV with the geometric normal (same as pbr_fragment, before normal mapping).
    let NdotV = max(dot(p.N, p.V), 0.0001);
    var diffuse_occlusion = vec3<f32>(s.occlusion);
    var specular_occlusion = 1.0;
    @if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
        let ssao_tex_pos = vec2<i32>(in.position.xy - view.viewport.xy);
        let ssao = textureLoad(screen_space_ambient_occlusion_texture, ssao_tex_pos, 0i).r;
        diffuse_occlusion = min(diffuse_occlusion, ssao_multibounce(ssao, p.material.base_color.rgb));
        let roughness = perceptualRoughnessToRoughness(p.material.perceptual_roughness);
        specular_occlusion = saturate(pow(NdotV + ssao, exp2(-16.0 * roughness - 1.0)) - 1.0 + ssao);
    }
    p.diffuse_occlusion = diffuse_occlusion;
    p.specular_occlusion = specular_occlusion;

    // With LOAD_PREPASS_NORMALS, N already came from the prepass (written by our prepass template).
    @if(!LOAD_PREPASS_NORMALS)
    p.N = surface_world_normal(in, is_front, s, flags);
    p.clearcoat_N = p.N;
    return p;
}
