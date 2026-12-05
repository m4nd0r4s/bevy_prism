// The user module of `dd_all.mat.ron` (tests/mat_save.rs): it only has to match the layout.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_all;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.roughness = dd_all::params.roughness;
    return s;
}
