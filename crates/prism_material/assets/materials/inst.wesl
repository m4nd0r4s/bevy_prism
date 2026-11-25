// Módulo do USUÁRIO de `InstMat` (tests/surface_instance.rs): a cor vem do #[instance] da
// entidade (GpuComponentArrayBuffer + MeshTag), o resto do material é partilhado.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::inst_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let inst = inst_mat::instance_at(in.tag);
    s.base_color = inst.color.rgb;
    s.roughness = inst_mat::params.roughness * inst.rough_scale;
    return s;
}
