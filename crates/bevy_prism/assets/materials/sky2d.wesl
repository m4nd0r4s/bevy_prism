// `sprite_game` demo (SurfaceMaterial2d, contract surface2d@1): sky animated by `in.time` —
// vertical gradient, wide bands scrolling down and three layers of stars at different
// speeds (parallax). No texture: the noise is a hash of the cell.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::sky2d;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    let t = in.time * sky2d::params.speed;
    let w = in.world_position;
    let k = clamp(w.y / 700.0 + 0.5, 0.0, 1.0);
    var c = mix(sky2d::params.bottom.rgb, sky2d::params.top.rgb, k);
    // Wide bands scrolling down (the background "moves" even where there are no stars).
    c *= 1.0 + 0.18 * sin((w.y + t * 60.0) * 0.012);
    for (var layer = 1; layer <= 3; layer++) {
        let l = f32(layer);
        let p = (w + vec2<f32>(0.0, t * 40.0 * l)) / (28.0 - 6.0 * l);
        let cell = floor(p);
        let h = hash(cell + l * 17.0);
        let d = length(fract(p) - 0.5);
        let star = step(0.985, h) * (1.0 - smoothstep(0.05, 0.2, d));
        c += vec3<f32>(0.6, 0.7, 0.9) * star * (0.4 + 0.3 * l);
    }
    s.color = c;
    return s;
}
