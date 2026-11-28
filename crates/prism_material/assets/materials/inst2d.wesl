// Material 2D de teste (tests/material2d.rs): cor por entidade (`#[instance]`, pelo MeshTag).
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::inst2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    let c = inst2d::instance_at(in.tag).color;
    s.color = c.rgb * inst2d::params.gain;
    return s;
}
