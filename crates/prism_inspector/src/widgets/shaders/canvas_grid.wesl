// prism_inspector: the dot grid behind the node canvas (§4.1). The view (`screen = zoom * p + offset`)
// comes in a uniform, so panning and zooming move the dots without touching the tree: a dot every
// `spacing` canvas units and a stronger, larger one at every fifth. The small dots fade out when
// they get too close together (below zoom 0.4); the strong ones stay.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Grid {
    // xy = offset (logical px), z = zoom, w = spacing (canvas units)
    view: vec4<f32>,
    // xy = size of the node (logical px)
    size: vec4<f32>,
    background: vec4<f32>,
    dot: vec4<f32>,
    major: vec4<f32>,
}

@group(1) @binding(0) var<uniform> grid: Grid;

// Coverage of a round dot of `radius` px at distance `d` px (one pixel of anti-aliasing).
fn dot_cover(d: f32, radius: f32) -> f32 {
    return clamp(radius + 0.5 - d, 0.0, 1.0);
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let screen = in.uv * grid.size.xy;
    let p = (screen - grid.view.xy) / grid.view.z;
    let s = grid.view.w;
    let z = grid.view.z;
    // Distance to the nearest grid point, in screen px.
    let q = (p / s - round(p / s)) * s * z;
    let d = length(q);
    // The strong dot: every fifth point.
    let m = (p / (s * 5.0) - round(p / (s * 5.0))) * s * 5.0 * z;
    let dm = length(m);
    // Fade the small dots out when they get close (a cell under 9.6 px is noise).
    let fade = clamp((s * z - 8.0) / 8.0, 0.0, 1.0);
    let small = dot_cover(d, 1.2 * max(z, 0.8)) * fade;
    let big = dot_cover(dm, 1.7 * max(z, 0.8));
    var c = mix(grid.background, grid.dot, small * grid.dot.a);
    c = mix(c, grid.major, big * grid.major.a);
    return c;
}
