// Módulo do USUÁRIO de `OffsetMat` (tests/surface_graph.rs): o vertex() lê um buffer escrito por
// um kernel (#[storage(read)]) e desloca a geometria por offsets[0].xyz, em TODOS os passes
// (main, prepass e sombras). Se uma sombra ler o buffer antes do kernel, ela sai deslocada.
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
