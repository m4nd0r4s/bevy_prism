// Copy (for prism_inspector_core/tests/inspector_2d.rs) of the test 2D material of prism_material/tests/material2d.rs: tint × optional texture, stripes per variant.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::paint2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    var c = paint2d::params.tint;
    @if(HAS_PATTERN) {
        c = c * textureSample(paint2d::pattern, paint2d::pattern_sampler, in.uv);
    }
    @if(STRIPES) {
        if fract(in.uv.x * 4.0) < 0.5 {
            c = vec4<f32>(c.rgb * 0.25, c.a);
        }
    }
    s.color = c.rgb;
    s.alpha = c.a;
    return s;
}
