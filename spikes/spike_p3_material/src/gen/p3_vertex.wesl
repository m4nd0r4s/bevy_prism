// Template de vértice gerado: reaproveita forward_io::{Vertex, decompress_vertex} do Bevy
// (atributos comprimidos) e chama o vertex() do usuário com um ponteiro para os Varyings.
import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
    forward_io::{Vertex, decompress_vertex},
};
import prism_generated::p3mat::PrismVertexOutput;
import package::materials::p3_user;

@vertex
fn vertex(vin: Vertex) -> PrismVertexOutput {
    let v = decompress_vertex(vin, vin.instance_index);
    var vary: p3_user::Varyings;
    let local = p3_user::vertex(v.position, &vary);
    let world_from_local = mesh_functions::get_world_from_local(vin.instance_index);
    var out: PrismVertexOutput;
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(local, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, vin.instance_index);
    out.instance_index = vin.instance_index;
    out.v_wave = vary.wave;
    out.v_tint = vary.tint;
    return out;
}
