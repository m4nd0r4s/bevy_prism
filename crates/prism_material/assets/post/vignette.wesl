// Vinheta escrita pelo usuário (tests/post_process.rs): a mesma fórmula da `Vignette` do Bevy
// 0.20.1 (bevy_post_process/effect_stack/vignette.wesl), para o teste diferencial
// `post_vignette_matches_bevy`.
import bevy_prism::post::PostInput;
import prism_generated::vignette_user::params;

fn post(in: PostInput) -> vec4<f32> {
    let color = in.color.rgb;
    if params.intensity < 1e-4 {
        return vec4(color, 1.0);
    }
    let resolution = in.size;
    let screen_aspect = resolution.x / resolution.y;
    let aspect_ratio = resolution / min(resolution.x, resolution.y);
    let centered_uv = in.uv - 0.5;
    let offset = (params.center - 0.5) * vec2<f32>(1.0, resolution.y / resolution.x);
    let uv_from_center = centered_uv - offset;
    var scale_vec = aspect_ratio * vec2<f32>(1.0, 1.0 / params.roundness);
    if screen_aspect >= 1.0 {
        scale_vec.x *= mix(1.0, 1.0 / screen_aspect, params.edge_compensation);
    } else {
        scale_vec.y *= mix(1.0, screen_aspect, params.edge_compensation);
    }
    let final_uv = uv_from_center * scale_vec;
    let dist = length(final_uv) * (1.0 / params.radius);
    let base_curve = 1.0 - (dist * dist);
    let factor = pow(clamp(base_curve, 0.0, 1.0), params.smoothness);
    return vec4(mix(color, params.color.rgb, (1.0 - factor) * params.intensity), 1.0);
}
