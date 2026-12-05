// A hand-written toon light: `toon_hand.pgraph` forwards to it (`model: Custom`), and
// `lights/toon.pgraph` is the same light authored as nodes. Both draw the same pixels.
// Divided by pi, as every BRDF is, so the radiance of a light is not a color.
// The bands and the softness are the material's params (`toon_hand` declares them).
import bevy_prism::surface::Surface;
import bevy_prism::light::LightInput;
import bevy_prism::shading::brdf::toon_steps;
import prism_generated::toon_hand;

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let steps = toon_steps(dot(l.N, l.L), toon_hand::params.bands, toon_hand::params.softness);
    return s.base_color * (steps * step(0.5, l.shadow)) * l.radiance / 3.1415927;
}
