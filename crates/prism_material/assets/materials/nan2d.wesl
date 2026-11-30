// Test 2D material (tests/debug2d.rs): known values in the Surface2d, a `debug::watch_*` at the
// selected pixel and, with `mode = 1`, a NaN in the `uv.x < 0.5, uv.y < 0.5` quadrant.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import bevy_prism::debug;
import prism_generated::nan2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    s.color = nan2d::params.tint.rgb;
    s.emissive = nan2d::params.glow.rgb;
    s.alpha = nan2d::params.tint.a;
    s.custom = vec4<f32>(in.uv, f32(in.tag), 0.0);
    if nan2d::params.mode == 1u && in.uv.x < 0.5 && in.uv.y < 0.5 {
        // sqrt of a negative: NaN only in this quadrant.
        s.color.r = sqrt(nan2d::params.tint.r - 2.0);
    }
    if debug::is_selected() {
        debug::watch_vec2(0u, in.uv);
        debug::watch_f32(1u, s.color.g * 2.0);
    }
    return s;
}
