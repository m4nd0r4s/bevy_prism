// prism_inspector: one wire of the node canvas (`widgets::node_canvas`): a cubic Bezier drawn in the
// fragment shader of the `UiMaterial` node that covers the wire's bounding box (the `curve_plot`
// technique). The wire never takes the pointer (`Pickable::IGNORE`): the canvas hit-tests it on the
// CPU with the same curve (`geom::wire_distance`).
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Wire {
    // xy = start, zw = end, in the node's local logical px
    pts: vec4<f32>,
    // x = line width (logical px), yz = node size (logical px), w = tangent length (logical px)
    params: vec4<f32>,
    color: vec4<f32>,
}

@group(1) @binding(0) var<uniform> wire: Wire;

fn bezier(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p3: vec2<f32>, t: f32) -> vec2<f32> {
    let u = 1.0 - t;
    return u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
}

fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let len2 = dot(ab, ab);
    var h = 0.0;
    if len2 > 1e-9 {
        h = clamp(dot(p - a, ab) / len2, 0.0, 1.0);
    }
    return length(p - (a + ab * h));
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv * wire.params.yz;
    let p0 = wire.pts.xy;
    let p3 = wire.pts.zw;
    let k = wire.params.w;
    let p1 = p0 + vec2<f32>(k, 0.0);
    let p2 = p3 - vec2<f32>(k, 0.0);
    var d = 1.0e9;
    var prev = p0;
    for (var i = 1; i <= 32; i = i + 1) {
        let q = bezier(p0, p1, p2, p3, f32(i) / 32.0);
        d = min(d, segment_distance(p, prev, q));
        prev = q;
    }
    let half = wire.params.x * 0.5;
    let a = clamp(half + 0.5 - d, 0.0, 1.0);
    return vec4<f32>(wire.color.rgb, wire.color.a * a);
}
