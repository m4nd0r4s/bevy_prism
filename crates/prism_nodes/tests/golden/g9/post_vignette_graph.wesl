// Exported from post/vignette_graph.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::post::PostInput;
import prism_generated::vignette_graph;

fn post(in: PostInput) -> vec4<f32> {
    let aspect = vec2<f32>(in.size.x / in.size.y, 1.0);
    let d = length((in.uv - 0.5) * aspect) / vignette_graph::params.radius;
    let k = clamp(1.0 - d * d, 0.0, 1.0);
    let factor = pow(k, vignette_graph::params.smoothness);
    return vec4<f32>(mix(in.color.rgb, vignette_graph::params.color.rgb, (1.0 - factor) * vignette_graph::params.intensity), in.color.a);
}
