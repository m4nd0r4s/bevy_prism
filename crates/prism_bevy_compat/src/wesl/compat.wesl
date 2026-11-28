// bevy_prism::compat — the ONLY WESL module that knows the internals of bevy_pbr 0.20.1.
// Registered as `embedded://bevy_prism/compat.wesl` by `prism_material`.
// Changes with every Bevy release; the `bevy_prism::surface@1` contract doesn't.
// Surface → PbrInput mapping: docs/surface-contract.md §4 (docs/phase-3-design.md §2.2).
// Evolved from spikes/spike_c_surface/src/gen/compat.wesl.

import bevy_pbr::render::{
    pbr_types,
    pbr_functions,
    pbr_fragment::pbr_input_from_vertex_output,
    mesh_bindings::mesh,
    mesh_functions,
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
// (mesh_view_bindings); prepass/shadow = group(0) binding(1) (prepass/mod.rs), and bevy_pbr
// doesn't expose a WESL module for the latter. Prism declares it.
@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> prepass_globals: Globals;

fn time() -> f32 {
    @if(PREPASS_PIPELINE)
    return prepass_globals.time;
    @else
    return globals.time;
}

fn delta_time() -> f32 {
    @if(PREPASS_PIPELINE)
    return prepass_globals.delta_time;
    @else
    return globals.delta_time;
}

// In the depth-only prepass (and in shadows) VertexOutput has no normal.
fn vertex_world_normal(in: VertexOutput) -> vec3<f32> {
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

fn is_double_sided(flags: u32) -> bool {
    return (flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
}

fn is_unlit(flags: u32) -> bool {
    return (flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u;
}

// The contract's SurfaceInput from Bevy's VertexOutput (forward, deferred or prepass).
// `flags` = the material's StandardMaterialFlags (double-sided fixes the back-face normal).
fn surface_input(in: VertexOutput, is_front: bool, flags: u32) -> SurfaceInput {
    var s: SurfaceInput;
    s.world_position = in.world_position.xyz;
    let front = pbr_functions::winding_corrected_front_facing(mesh[in.instance_index].flags, is_front);
    s.world_normal = normalize(pbr_functions::prepare_world_normal(vertex_world_normal(in), is_double_sided(flags), front));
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
    // Regular mesh: the user instance is 0 (GpuInstances changes this, wave 3).
    s.instance_index = 0u;
    s.tag = mesh_functions::get_tag(in.instance_index);
    s.time = time();
    return s;
}

// Final (world-space) normal from the Surface. Used in forward/deferred AND in the normal
// prepass: it must be the same in both, because with NormalPrepass + MSAA off Bevy reads the
// prepass normal in the main pass (LOAD_PREPASS_NORMALS).
fn surface_world_normal(in: VertexOutput, is_front: bool, s: Surface, flags: u32) -> vec3<f32> {
    return normalize(surface_normal_unnormalized(in, is_front, s, flags));
}

// Normal for the normal prepass target. Like Bevy's pbr_prepass.wesl, without a normal map the
// interpolated normal goes out UNnormalized (SSAO and LOAD_PREPASS_NORMALS read exactly this).
fn surface_prepass_normal(in: VertexOutput, is_front: bool, s: Surface, flags: u32) -> vec3<f32> {
    return surface_normal_unnormalized(in, is_front, s, flags);
}

fn surface_normal_unnormalized(in: VertexOutput, is_front: bool, s: Surface, flags: u32) -> vec3<f32> {
    let double_sided = is_double_sided(flags);
    let front = pbr_functions::winding_corrected_front_facing(mesh[in.instance_index].flags, is_front);
    let world_normal = pbr_functions::prepare_world_normal(vertex_world_normal(in), double_sided, front);
    if s.normal_space == NORMAL_SPACE_WORLD {
        return normalize(s.normal);
    }
    // Tangent space: only with tangents; (0,0,1) = no perturbation.
    @if((PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS) || (!PREPASS_PIPELINE && VERTEX_TANGENTS)) {
        if any(s.normal != vec3<f32>(0.0, 0.0, 1.0)) {
            let TBN = pbr_functions::calculate_tbn_mikktspace(world_normal, vertex_world_tangent(in));
            // apply_normal_mapping expects the "texture" value in [0,1].
            return pbr_functions::apply_normal_mapping(flags, TBN, double_sided, front, s.normal * 0.5 + 0.5);
        }
    }
    return world_normal;
}

// Bevy's PbrInput from the Surface (forward and deferred). `flags`/`alpha_cutoff` come from the
// hidden fields of the material's `params` uniform.
@if(!PREPASS_PIPELINE || DEFERRED_PREPASS)
fn pbr_input_from_surface(
    in: VertexOutput,
    is_front: bool,
    s: Surface,
    flags: u32,
    alpha_cutoff: f32,
) -> pbr_types::PbrInput {
    var p = pbr_input_from_vertex_output(in, is_front, is_double_sided(flags));
    p.material.flags = flags;
    p.material.alpha_cutoff = alpha_cutoff;
    p.material.base_color = vec4<f32>(s.base_color, s.alpha);
    p.material.emissive = vec4<f32>(s.emissive, 0.0); // .a = emissive_exposure_weight
    p.material.metallic = s.metallic;
    p.material.perceptual_roughness = s.roughness;
    p.material.reflectance = vec3<f32>(s.reflectance);
    p.material.ior = s.ior;
    // Like pbr_fragment: thickness scales with the transform ("squashed" mesh); uses the
    // geometric N (the one from pbr_input_from_vertex_output).
    p.material.thickness = s.thickness * length(
        (transpose(mesh[in.instance_index].world_from_local) * vec4<f32>(p.N, 0.0)).xyz
    );
    p.material.specular_transmission = s.transmission;
    p.material.diffuse_transmission = s.subsurface;
    p.material.clearcoat = s.clearcoat;
    p.material.clearcoat_perceptual_roughness = s.clearcoat_roughness;
    p.material.anisotropy_strength = s.anisotropy;
    p.material.anisotropy_rotation = s.anisotropy_dir;
    if is_unlit(flags) {
        // Unlit: emissive is added to the color (in deferred, the color goes to the emissive channel).
        p.material.base_color = vec4<f32>(s.base_color + s.emissive, s.alpha);
    }

    // NdotV with the geometric normal (like pbr_fragment, before normal mapping).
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

    // With LOAD_PREPASS_NORMALS, N already came from the prepass (written by the prepass
    // template with the same surface_world_normal).
    @if(!LOAD_PREPASS_NORMALS) {
        p.N = surface_world_normal(in, is_front, s, flags);
        // Like pbr_fragment: with LOAD_PREPASS_NORMALS, clearcoat_N keeps the default from
        // pbr_input_new() (Bevy only sets it to N outside that case).
        p.clearcoat_N = p.N;
        // Anisotropy (KHR_materials_anisotropy), like pbr_fragment.wesl: T/B from the TBN of the
        // geometric normal. Without tangents (or with prepass normals) there is no anisotropy.
        @if(PBR_ANISOTROPY_TEXTURE_SUPPORTED && VERTEX_UVS && VERTEX_TANGENTS && STANDARD_MATERIAL_ANISOTROPY) {
            let TBN = pbr_functions::calculate_tbn_mikktspace(p.world_normal, vertex_world_tangent(in));
            p.anisotropy_strength = s.anisotropy;
            let anisotropy_T = normalize(TBN * vec3<f32>(s.anisotropy_dir, 0.0));
            p.anisotropy_T = anisotropy_T;
            p.anisotropy_B = normalize(cross(p.world_normal, anisotropy_T));
        }
    }
    return p;
}
