// Copy (for prism_inspector_core/tests/inspector_2d.rs) of the test 2D material of prism_material/tests/material2d.rs: alpha = uv.x, for the blend modes.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::grad2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    s.color = grad2d::params.tint.rgb;
    s.alpha = in.uv.x;
    return s;
}
