// prism_inspector: the node canvas's minimap (§4.1): one draw for the whole map. The nodes are a
// list of rectangles in a storage buffer (rewritten when the layout changes, never on a pan) with
// their category colors; the area the canvas shows is a rectangle in the uniform (the only thing a
// pan changes). Coordinates are in the panel's logical px.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Minimap {
    // x = panel width, y = panel height, z = how many rectangles, w = unused
    panel: vec4<f32>,
    // xy = the viewport rectangle's top left, zw = its size
    view: vec4<f32>,
    // the viewport rectangle's color
    accent: vec4<f32>,
}

@group(1) @binding(0) var<uniform> mm: Minimap;
// Two entries per rectangle: xy = top left, zw = size; then its color.
@group(1) @binding(1) var<storage, read> rects: array<vec4<f32>>;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv * mm.panel.xy;
    var rgb = vec3<f32>(0.0, 0.0, 0.0);
    var alpha = 0.0;
    let n = u32(mm.panel.z);
    for (var i = 0u; i < n; i = i + 1u) {
        let r = rects[i * 2u];
        let q = p - r.xy;
        if q.x >= 0.0 && q.y >= 0.0 && q.x <= r.z && q.y <= r.w {
            let c = rects[i * 2u + 1u];
            // Over: later rectangles are on top.
            rgb = mix(rgb, c.rgb, c.a);
            alpha = alpha + (1.0 - alpha) * c.a;
        }
    }
    // The viewport: a 1.5 px border and a faint fill.
    let v = mm.view;
    let inside = p.x >= v.x && p.y >= v.y && p.x <= v.x + v.z && p.y <= v.y + v.w;
    let edge = min(min(p.x - v.x, v.x + v.z - p.x), min(p.y - v.y, v.y + v.w - p.y));
    if inside {
        let border = 1.0 - smoothstep(1.0, 1.8, edge);
        let fill = 0.10 * mm.accent.a;
        let a = max(border * mm.accent.a, fill);
        rgb = mix(rgb, mm.accent.rgb, a);
        alpha = alpha + (1.0 - alpha) * a;
    }
    return vec4<f32>(rgb, alpha);
}
