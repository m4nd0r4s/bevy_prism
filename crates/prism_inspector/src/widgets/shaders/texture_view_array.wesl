// prism_inspector: 2D array viewer (one layer, `textureLoad`)
// Same channels/exposure/checkerboard as `texture_view.wesl`, but with `textureLoad` (no
// sampler): for textures a sampler cannot filter (`R32Float`, `Rgba32Float`) and for arrays and 3D.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct ViewParams {
    // channels shown (1 = yes): r, g, b, a
    channels: vec4<f32>,
    // x = mip, y = exposure (EV), z = 1 shows alpha as gray, w = checkerboard behind
    settings: vec4<f32>,
    // x = layer or slice (array and 3D viewers), y = channels the format has (1 = gray)
    extra: vec4<f32>,
}

@group(1) @binding(0) var<uniform> view: ViewParams;
@group(1) @binding(1) var image: texture_2d_array<f32>;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let levels = i32(textureNumLevels(image));
    let mip = clamp(i32(view.settings.x), 0, levels - 1);
    let dims = vec2<i32>(textureDimensions(image, mip));
    let p = clamp(vec2<i32>(in.uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let layer = clamp(i32(view.extra.x), 0, i32(textureNumLayers(image)) - 1);
    var c = textureLoad(image, p, layer, mip);
    // A single-channel format (R32Float, R8, ...): gray.
    if view.extra.y < 1.5 {
        c = vec4<f32>(c.r, c.r, c.r, 1.0);
    }
    let k = exp2(view.settings.y);
    var rgb = c.rgb * k * view.channels.rgb;
    // A single channel: in gray.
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
