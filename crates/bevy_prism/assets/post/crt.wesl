// `sprite_game` demo: 2D post-processing (core = "2d", AfterTonemap, no `reads`: the 2D camera has no
// prepass). Scanlines: every other band of `line_px` pixels is darkened, plus a tint.
import bevy_prism::post::PostInput;
import prism_generated::crt::params;

fn post(in: PostInput) -> vec4<f32> {
    let row = u32(in.frag_coord.y / params.line_px) % 2u;
    let k = select(1.0, params.line_dark, row == 1u);
    return vec4<f32>(in.color.rgb * k * params.tint.rgb, in.color.a);
}
