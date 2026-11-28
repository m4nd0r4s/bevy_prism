// Material 2D de teste (tests/material2d.rs): hook `vertex2d()` que desloca o quad no mundo.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d, Vertex2dInput, Vertex2dOut, default_vertex2d};
import prism_generated::shift2d;

fn vertex2d(in: Vertex2dInput) -> Vertex2dOut {
    var o = default_vertex2d(in);
    o.world_position = o.world_position + vec3<f32>(shift2d::params.offset, 0.0);
    return o;
}

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    s.color = shift2d::params.tint.rgb;
    return s;
}
