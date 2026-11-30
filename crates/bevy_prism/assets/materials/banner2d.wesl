// Banner of the `material2d` example: a dynamic 2D material (no Rust type, banner2d.mat.ron), a
// horizontal gradient from `left` to `right`; the `STRIPES` variant darkens every other band.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::banner2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    s.color = mix(banner2d::params.left.rgb, banner2d::params.right.rgb, in.uv.x);
@if(STRIPES) {
    if fract(in.uv.x * 24.0) < 0.5 {
        s.color = s.color * 0.8;
    }
}
    return s;
}
