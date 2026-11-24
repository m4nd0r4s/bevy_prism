// GERADO pelo Prism (spike C): fragment do prepass (depth/normal/motion) e dos shadow passes.
// Só precisa de alpha (masked) + normal — mas chama o MESMO surface().

import bevy_pbr::prepass::io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::pbr_prepass_functions;
import bevy_prism::compat;
import package::materials::ref_surface;
import prism_generated::ref_mat::params;

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let s = ref_surface::surface(compat::surface_input(in, is_front));
@if(MAY_DISCARD)
    pbr_prepass_functions::prepass_alpha_discard(params.flags, params.alpha_cutoff, vec4<f32>(s.base_color, s.alpha));

    var out: FragmentOutput;
@if(NORMAL_PREPASS)
    out.normal = vec4<f32>(compat::surface_world_normal(in, is_front, s, params.flags) * 0.5 + vec3<f32>(0.5), 1.0);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(MOTION_VECTOR_PREPASS)
    out.motion_vector = pbr_prepass_functions::calculate_motion_vector(in.world_position, in.previous_world_position);
    return out;
}
@else
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) {
    let s = ref_surface::surface(compat::surface_input(in, is_front));
    pbr_prepass_functions::prepass_alpha_discard(params.flags, params.alpha_cutoff, vec4<f32>(s.base_color, s.alpha));
}
