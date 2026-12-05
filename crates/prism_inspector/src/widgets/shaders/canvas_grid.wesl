// prism_inspector: the dot grid behind the node canvas. The view (`screen = zoom * p + offset`) comes
// in a uniform, so panning and zooming move the dots without touching the tree.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Grid {
    // xy = offset (logical px), z = zoom, w = spacing (canvas units)
    view: vec4<f32>,
    // xy = size of the node (logical px)
    size: vec4<f32>,
    background: vec4<f32>,
    dot: vec4<f32>,
}

@group(1) @binding(0) var<uniform> grid: Grid;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let screen = in.uv * grid.size.xy;
    let p = (screen - grid.view.xy) / grid.view.z;
    let s = grid.view.w;
    // Distance to the nearest grid point, in screen px.
    let q = (p / s - round(p / s)) * s * grid.view.z;
    let d = length(q);
    // Major points every 8 cells.
    let m = (p / (s * 8.0) - round(p / (s * 8.0))) * s * 8.0 * grid.view.z;
    let dm = length(m);
    // Fade the small dots out when they get too close together.
    let fade = clamp((s * grid.view.z - 6.0) / 6.0, 0.0, 1.0);
    let small = (1.0 - smoothstep(0.6, 1.4, d)) * fade;
    let big = 1.0 - smoothstep(1.0, 2.0, dm);
    let a = max(small * 0.55, big);
    return mix(grid.background, grid.dot, a * grid.dot.a);
}
