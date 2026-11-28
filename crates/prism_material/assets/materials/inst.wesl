// USER module of `InstMat` (tests/surface_instance.rs): the color comes from the entity's
// #[instance] (GpuComponentArrayBuffer + MeshTag), the rest of the material is shared.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::inst_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let inst = inst_mat::instance_at(in.tag);
    s.base_color = inst.color.rgb;
    s.roughness = inst_mat::params.roughness * inst.rough_scale;
    return s;
}
