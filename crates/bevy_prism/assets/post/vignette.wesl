// Exemplo post_effects: vinheta escrita pelo usuário, depois do tonemapping (AfterTonemap).
import bevy_prism::post::PostInput;
import prism_generated::vignette::params;

fn post(in: PostInput) -> vec4<f32> {
    let aspect = vec2<f32>(in.size.x / in.size.y, 1.0);
    let d = length((in.uv - 0.5) * aspect) / params.radius;
    let k = clamp(1.0 - d * d, 0.0, 1.0);
    let factor = pow(k, params.smoothness);
    return vec4(mix(in.color.rgb, params.color.rgb, (1.0 - factor) * params.intensity), in.color.a);
}
