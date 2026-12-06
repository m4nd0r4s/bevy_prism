// neon_2d example: the CRT. One full-screen effect after the tonemapping, on the camera that sits on top of the
// 2D scene and the particles (`core = "both"`), so it sees the whole frame:
//   * barrel distortion (`curve`): the image bulges and the corners round off to black,
//   * chromatic aberration that grows toward the edges (`aberration`, in uv),
//   * scanlines (`lines` of them over the screen's height, `line_dark` how deep),
//   * a vignette and a slight flicker.
import bevy_prism::post::{PostInput, sample_source};
import prism_generated::neon_crt::params;

fn post(in: PostInput) -> vec4<f32> {
    let c = in.uv * 2.0 - 1.0;
    let r2 = dot(c, c);
    let warped = c * (1.0 + params.curve * r2) / (1.0 + params.curve);
    let uv = warped * 0.5 + 0.5;
    let inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
    let uc = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    // The red and blue channels are sampled a little outward and inward.
    let shift = c * params.aberration * (0.35 + r2);
    let r = sample_source(clamp(uc + shift, vec2<f32>(0.001), vec2<f32>(0.999))).r;
    let g = sample_source(uc).g;
    let b = sample_source(clamp(uc - shift, vec2<f32>(0.001), vec2<f32>(0.999))).b;
    var rgb = vec3<f32>(r, g, b);
    // Scanlines: a fixed number of them over the height, whatever the resolution.
    let line = 0.5 + 0.5 * cos(uv.y * params.lines * 6.2831853);
    rgb *= mix(1.0, 1.0 - params.line_dark, line * line);
    // Vignette and flicker.
    let vig = 1.0 - params.vignette * smoothstep(0.35, 1.55, r2);
    let flicker = 1.0 + 0.012 * sin(in.time * 83.0) + 0.008 * sin(in.time * 11.0);
    rgb *= vig * flicker * inside;
    return vec4<f32>(rgb, in.color.a);
}
