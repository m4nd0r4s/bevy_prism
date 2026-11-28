// Demo `sprite_game`: pós 2D (core = "2d", AfterTonemap, sem `reads`: a câmera 2D não tem
// prepass). Linhas de varredura: uma faixa de `line_px` pixels escurecida a cada duas, e um tom.
import bevy_prism::post::PostInput;
import prism_generated::crt::params;

fn post(in: PostInput) -> vec4<f32> {
    let row = u32(in.frag_coord.y / params.line_px) % 2u;
    let k = select(1.0, params.line_dark, row == 1u);
    return vec4<f32>(in.color.rgb * k * params.tint.rgb, in.color.a);
}
