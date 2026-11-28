// USER module of `OffsetMat` (tests/surface_graph.rs): vertex() reads a buffer written by
// a kernel (#[storage(read)]) and displaces the geometry by offsets[0].xyz, in ALL passes
// (main, prepass and shadows). If a shadow reads the buffer before the kernel, it comes out displaced.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import prism_generated::offset_mat;

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    out.world_position += offset_mat::offsets[0].xyz;
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = offset_mat::params.base_color.rgb;
    return s;
}
