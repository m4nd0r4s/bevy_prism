// Material 2D de teste (tests/material2d.rs): alfa = uv.x, para os modos de blend.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::grad2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    s.color = grad2d::params.tint.rgb;
    s.alpha = in.uv.x;
    return s;
}
