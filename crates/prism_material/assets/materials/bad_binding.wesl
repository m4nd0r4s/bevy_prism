// USER module with a wrong hand-written binding (tests/surface_validation.rs,
// prism-aov.27): the material declares `tint: Vec4` in the `params` uniform and a 2D `albedo`, but this
// shader declares `albedo` as a 3D texture, reads an item the generated module does not have and a field
// the `params` struct does not have (prism-aov.39).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::bad_binding;

@group(3) @binding(1) var albedo: texture_3d<f32>;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = bad_binding::params.tint.rgb * bad_binding::roughnes;
    s.alpha = bad_binding::params.tnt.a;
    return s;
}
