// prism_inspector: one wire of the node canvas (`widgets::node_canvas`): a cubic Bezier drawn in the
// fragment shader of the `UiMaterial` node that covers the wire's bounding box (the `curve_plot`
// technique). The wire never takes the pointer (`Pickable::IGNORE`): the canvas hit-tests it on the
// CPU with the same curve (`geom::wire_distance`).
//
// Three looks, chosen by `flow.w` (§4.3): 0 solid, 1 **flow** (dashes that travel along the wire
// with `globals.time`: the `GlobalsUniform` that `bevy_ui_render` binds for every UI material, so
// the animation costs no CPU: the uniform never changes while it plays), 2 **dashed** and still
// (a muted node's pass-through, and the animated wires above the cap).
import bevy_ui_render::ui_vertex_output::UiVertexOutput;
import bevy_render::globals::Globals;

struct FlowWire {
    // xy = start, zw = end, in the node's local logical px
    pts: vec4<f32>,
    // x = line width (logical px), yz = node size (logical px), w = tangent length (logical px)
    params: vec4<f32>,
    color: vec4<f32>,
    // x = speed (px per second along the wire), y = dash period (px), z = dash length as a fraction
    // of the period, w = look (0 solid, 1 flow, 2 dashed)
    flow: vec4<f32>,
}

@group(0) @binding(1) var<uniform> globals: Globals;
@group(1) @binding(0) var<uniform> wire: FlowWire;

fn bezier(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p3: vec2<f32>, t: f32) -> vec2<f32> {
    let u = 1.0 - t;
    return u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv * wire.params.yz;
    let p0 = wire.pts.xy;
    let p3 = wire.pts.zw;
    let k = wire.params.w;
    let p1 = p0 + vec2<f32>(k, 0.0);
    let p2 = p3 - vec2<f32>(k, 0.0);
    let look = wire.flow.w;
    // The nearest point on a 32-segment polyline, and how far along the wire it is.
    var d = 1.0e9;
    var along = 0.0;
    var walked = 0.0;
    var prev = p0;
    for (var i = 1; i <= 32; i = i + 1) {
        let q = bezier(p0, p1, p2, p3, f32(i) / 32.0);
        let seg = q - prev;
        let len = length(seg);
        let h = clamp(dot(p - prev, seg) / max(len * len, 1.0e-9), 0.0, 1.0);
        let dd = length(p - (prev + seg * h));
        if dd < d {
            d = dd;
            along = walked + h * len;
        }
        walked = walked + len;
        prev = q;
    }
    let coverage = clamp(wire.params.x * 0.5 + 0.5 - d, 0.0, 1.0);
    if look < 0.5 {
        return vec4<f32>(wire.color.rgb, wire.color.a * coverage);
    }
    if look < 1.5 {
        // The wire itself dim, the dashes bright and travelling.
        let f = fract((along - globals.time * wire.flow.x) / wire.flow.y);
        let dash = smoothstep(0.0, 0.12, f) * (1.0 - smoothstep(wire.flow.z, wire.flow.z + 0.12, f));
        let rgb = mix(wire.color.rgb, vec3<f32>(1.0, 1.0, 1.0), dash);
        let a = mix(0.38, 1.0, dash);
        return vec4<f32>(rgb, wire.color.a * coverage * a);
    }
    // Dashed and still: 6 on, 5 off.
    let f = fract(along / wire.flow.y);
    let dash = smoothstep(0.0, 0.05, f) * (1.0 - smoothstep(wire.flow.z, wire.flow.z + 0.05, f));
    return vec4<f32>(wire.color.rgb, wire.color.a * coverage * dash);
}
