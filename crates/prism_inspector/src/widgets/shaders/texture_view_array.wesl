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
    // The view of the texture: xy = the texture's uv at the middle of the box, zw = how much
    // texture uv the box spans (the zoom and the pan; 0.5 0.5 1 1 shows the whole texture).
    xform: vec4<f32>,
    // x = 1 shows the luminance, y = 1 repeats the texture outside its edges, z = 1 reads the
    // nearest texel (no filtering: crisp texels when zoomed in)
    mode: vec4<f32>,
}

@group(1) @binding(0) var<uniform> view: ViewParams;
@group(1) @binding(1) var image: texture_2d_array<f32>;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    // The node's uv to the texture's: the zoom and the pan.
    var tuv = view.xform.xy + (in.uv - vec2<f32>(0.5)) * view.xform.zw;
    if view.mode.y > 0.5 {
        tuv = fract(tuv);
    } else if tuv.x < 0.0 || tuv.y < 0.0 || tuv.x >= 1.0 || tuv.y >= 1.0 {
        // Outside the texture: the surround.
        return vec4<f32>(0.055, 0.06, 0.07, 1.0);
    }
    let levels = i32(textureNumLevels(image));
    let mip = clamp(i32(view.settings.x), 0, levels - 1);
    let dims = vec2<i32>(textureDimensions(image, mip));
    let p = clamp(vec2<i32>(tuv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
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
    if view.mode.x > 0.5 {
        rgb = vec3<f32>(dot(c.rgb * k, vec3<f32>(0.2126, 0.7152, 0.0722)));
    }
    if view.settings.z > 0.5 {
        rgb = vec3<f32>(c.a);
    }
    let check = select(0.18, 0.28, (fract(in.uv.x * in.size.x / 16.0) < 0.5) != (fract(in.uv.y * in.size.y / 16.0) < 0.5));
    let a = select(1.0, c.a, view.channels.a > 0.5 && view.settings.z < 0.5);
    let bgc = select(vec3<f32>(0.0), vec3<f32>(check), view.settings.w > 0.5);
    return vec4<f32>(mix(bgc, rgb, a), 1.0);
}
