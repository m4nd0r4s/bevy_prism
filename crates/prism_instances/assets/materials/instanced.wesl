// USER module of `InstancedMat` (tests/surface_instances.rs). The SAME surface()/vertex() serves
// both paths: GpuInstances (instance_index = instance of the draw, tag = 0) and regular entities
// (instance_index = 0, tag = MeshTag). The index `instance_index + tag` picks the position and
// the color in the material's #[storage(read)] buffers.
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
