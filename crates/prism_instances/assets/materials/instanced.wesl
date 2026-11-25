// Módulo do USUÁRIO de `InstancedMat` (tests/surface_instances.rs). O MESMO surface()/vertex()
// serve aos dois caminhos: GpuInstances (instance_index = instância do desenho, tag = 0) e
// entidades comuns (instance_index = 0, tag = MeshTag). O índice `instance_index + tag` escolhe a
// posição e a cor nos #[storage(read)] do material.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import prism_generated::instanced_mat;

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    out.world_position += instanced_mat::placements[in.instance_index + in.tag].xyz;
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = instanced_mat::colors[in.instance_index + in.tag].rgb;
    s.roughness = instanced_mat::params.roughness;
    @if(PRISM_GPU_INSTANCES)
    s.metallic = 0.0;
    return s;
}
