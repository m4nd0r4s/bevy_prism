// GERADO pelo Prism (spike C): vertex shader único para main pass, prepass, deferred e
// shadow passes, com o hook `vertex()` do utilizador.
// Simplificação do spike: sem skinning/morph e sem atributos comprimidos
// (o template real copiaria esses caminhos de bevy_pbr::render::mesh / prepass::prepass).

import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
};
import bevy_prism::compat;
import bevy_prism::surface::{VertexInput, VertexOut};
import package::materials::ref_surface;

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::VertexOutput;
@else
import bevy_pbr::render::forward_io::VertexOutput;

// Layout de vértices próprio: as locations seguem as do Bevy para cada pipeline.
// No prepass sem normais o Rust (Material::specialize) acrescenta o atributo NORMAL na
// location 3 e define PRISM_PREPASS_NORMALS, para o hook poder deslocar ao longo da normal.
struct PrismVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
@if(PREPASS_PIPELINE && VERTEX_UVS_A)
    @location(1) uv: vec2<f32>,
@if(PREPASS_PIPELINE && (NORMAL_PREPASS_OR_DEFERRED_PREPASS || PRISM_PREPASS_NORMALS))
    @location(3) normal: vec3<f32>,
@if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS)
    @location(4) tangent: vec4<f32>,
@if(!PREPASS_PIPELINE && VERTEX_NORMALS)
    @location(1) normal: vec3<f32>,
@if(!PREPASS_PIPELINE && VERTEX_UVS_A)
    @location(2) uv: vec2<f32>,
@if(!PREPASS_PIPELINE && VERTEX_TANGENTS)
    @location(4) tangent: vec4<f32>,
}

@vertex
fn vertex(v: PrismVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);

    var hin: VertexInput;
    hin.local_position = v.position;
@if((PREPASS_PIPELINE && (NORMAL_PREPASS_OR_DEFERRED_PREPASS || PRISM_PREPASS_NORMALS)) || (!PREPASS_PIPELINE && VERTEX_NORMALS))
    hin.local_normal = v.normal;
@else
    hin.local_normal = vec3<f32>(0.0, 1.0, 0.0);
@if(VERTEX_UVS_A)
    hin.uv = v.uv;
@else
    hin.uv = vec2<f32>(0.0);
    hin.instance_index = v.instance_index;
    hin.time = compat::time();

    let h: VertexOut = ref_surface::vertex(hin);

    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(h.local_position, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);

@if(PREPASS_PIPELINE && UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}

@if(VERTEX_UVS_A)
    out.uv = v.uv;

@if((PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS) || (!PREPASS_PIPELINE && VERTEX_NORMALS))
    out.world_normal = mesh_functions::mesh_normal_local_to_world(h.local_normal, v.instance_index);

@if((PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS) || (!PREPASS_PIPELINE && VERTEX_TANGENTS))
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, v.tangent, v.instance_index);

@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
    // Nota: com hook dependente do tempo, o Prism teria de chamar vertex() com o tempo
    // do frame anterior aqui. No spike o hook é estático.
    let prev = mesh_functions::get_previous_world_from_local(v.instance_index);
    out.previous_world_position = mesh_functions::mesh_position_local_to_world(prev, vec4<f32>(h.local_position, 1.0));
}

    out.instance_index = v.instance_index;
    return out;
}
