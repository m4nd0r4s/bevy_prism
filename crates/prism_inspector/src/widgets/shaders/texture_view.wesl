// prism_inspector: visualizador de textura (widget `texture_view`): canais, mip e exposição.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct ViewParams {
    // canais mostrados (1 = sim): r, g, b, a
    channels: vec4<f32>,
    // x = mip, y = exposição (EV), z = 1 mostra o alfa como cinza, w = xadrez atrás
    settings: vec4<f32>,
}

@group(1) @binding(0) var<uniform> view: ViewParams;
@group(1) @binding(1) var image: texture_2d<f32>;
@group(1) @binding(2) var image_sampler: sampler;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(image, image_sampler, in.uv, view.settings.x);
    let k = exp2(view.settings.y);
    var rgb = c.rgb * k * view.channels.rgb;
    // Um canal só: em cinza.
    let n = view.channels.r + view.channels.g + view.channels.b;
    if n == 1.0 {
        let v = dot(c.rgb * k, view.channels.rgb);
        rgb = vec3<f32>(v);
    }
    if view.settings.z > 0.5 {
        rgb = vec3<f32>(c.a);
    }
    let check = select(0.18, 0.28, (fract(in.uv.x * in.size.x / 16.0) < 0.5) != (fract(in.uv.y * in.size.y / 16.0) < 0.5));
    let a = select(1.0, c.a, view.channels.a > 0.5 && view.settings.z < 0.5);
    let bgc = select(vec3<f32>(0.0), vec3<f32>(check), view.settings.w > 0.5);
    return vec4<f32>(mix(bgc, rgb, a), 1.0);
}
