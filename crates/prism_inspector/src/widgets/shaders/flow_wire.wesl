// SPIKE (e) of U0: a node-canvas wire as a Bezier with dashes that travel along it. The dashes read
// `globals.time` (the `GlobalsUniform` that `bevy_ui_render` binds for every UI material), so the
// flow costs no CPU: the material's uniform never changes while it animates.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;
import bevy_render::globals::Globals;

struct FlowWire {
    // xy = start, zw = end, in the node's local logical px
    pts: vec4<f32>,
    // x = line width (logical px), yz = node size (logical px), w = tangent length (logical px)
    params: vec4<f32>,
    color: vec4<f32>,
    // x = speed (px per second along the wire), y = dash period (px), z = dash length as a fraction
    // of the period, w = 1 to animate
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
    var a = 1.0;
    if wire.flow.w > 0.5 {
        let f = fract((along - globals.time * wire.flow.x) / wire.flow.y);
        let dash = smoothstep(0.0, 0.1, f) * (1.0 - smoothstep(wire.flow.z, wire.flow.z + 0.1, f));
        a = mix(0.16, 1.0, dash);
    }
    return vec4<f32>(wire.color.rgb, wire.color.a * coverage * a);
}
