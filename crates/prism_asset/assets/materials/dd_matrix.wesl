// A matrix param (tests/dynamic_data.rs): the base color is the matrix times the tint.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_matrix;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = (dd_matrix::params.m * dd_matrix::params.tint).rgb;
    s.roughness = 0.5;
    return s;
}
