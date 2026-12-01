// prism_inspector: the curve editor's plot (`curve_editor` widget): grid, zero line, the curve as an
// anti-aliased polyline with a filled area, and the preview marker. The points are `(t, value)`
// pairs from `Curve::sample` (the CPU reference), two per `vec4`.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct CurvePlot {
    // x = points, y = lo, z = hi, w = line half width (px)
    params: vec4<f32>,
    // x = t major step, y = t minor step, z = value major step, w = value minor step (0 = none)
    grid: vec4<f32>,
    // x = preview t (< 0: none), y = 1 draws the grid
    marks: vec4<f32>,
    line: vec4<f32>,
    background: vec4<f32>,
    grid_color: vec4<f32>,
    points: array<vec4<f32>, 64>,
}

@group(1) @binding(0) var<uniform> plot: CurvePlot;

fn point(i: i32) -> vec2<f32> {
    let q = plot.points[i / 2];
    if (i % 2) == 0 {
        return q.xy;
    }
    return q.zw;
}

// Pixel position (y down) of the point (t, v).
fn to_px(p: vec2<f32>, size: vec2<f32>) -> vec2<f32> {
    let lo = plot.params.y;
    let span = max(plot.params.z - lo, 1e-6);
    return vec2<f32>(p.x * size.x, (1.0 - (p.y - lo) / span) * size.y);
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

// Distance (px) from `x` to the nearest multiple of `step` in a space where one unit is `px_per_unit` px.
fn grid_distance(x: f32, step: f32, px_per_unit: f32) -> f32 {
    return abs(x - round(x / step) * step) * px_per_unit;
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let size = max(in.size, vec2<f32>(1.0));
    let p = in.uv * size;
    let lo = plot.params.y;
    let span = max(plot.params.z - lo, 1e-6);
    var out = plot.background;

    if plot.marks.y > 0.5 {
        let t = in.uv.x;
        let v = lo + (1.0 - in.uv.y) * span;
        let px_v = size.y / span;
        var g = 0.0;
        if plot.grid.y > 0.0 && grid_distance(t, plot.grid.y, size.x) < 0.5 {
            g = max(g, 0.35);
        }
        if plot.grid.w > 0.0 && grid_distance(v, plot.grid.w, px_v) < 0.5 {
            g = max(g, 0.35);
        }
        if plot.grid.x > 0.0 && grid_distance(t, plot.grid.x, size.x) < 0.6 {
            g = max(g, 0.8);
        }
        if plot.grid.z > 0.0 && grid_distance(v, plot.grid.z, px_v) < 0.6 {
            g = max(g, 0.8);
        }
        // The zero line.
        if abs(v) * px_v < 0.8 && lo < 0.0 {
            g = 1.0;
        }
        out = mix(out, plot.grid_color, g);
    }

    let n = i32(plot.params.x);
    if n >= 2 {
        var d = 1e9;
        var y_at = 1e9;
        var y_marker = 1e9;
        let marker_x = plot.marks.x * size.x;
        for (var i = 0; i < n - 1; i = i + 1) {
            let a = to_px(point(i), size);
            let b = to_px(point(i + 1), size);
            d = min(d, segment_distance(p, a, b));
            let dx = max(b.x - a.x, 1e-6);
            if p.x >= a.x && p.x <= b.x {
                y_at = mix(a.y, b.y, clamp((p.x - a.x) / dx, 0.0, 1.0));
            }
            if marker_x >= a.x && marker_x <= b.x {
                y_marker = mix(a.y, b.y, clamp((marker_x - a.x) / dx, 0.0, 1.0));
            }
        }
        // Area between the curve and the zero line (or the bottom edge if 0 is out of range).
        let base = clamp(to_px(vec2<f32>(0.0, 0.0), size).y, 0.0, size.y);
        if y_at < 1e8 && p.y >= min(y_at, base) && p.y <= max(y_at, base) {
            out = mix(out, plot.line, 0.14);
        }
        let hw = plot.params.w;
        out = mix(out, plot.line, 1.0 - smoothstep(hw - 0.5, hw + 0.5, d));
        // The preview marker: a vertical line and a dot on the curve.
        if plot.marks.x >= 0.0 {
            if abs(p.x - marker_x) < 0.75 {
                out = mix(out, vec4<f32>(1.0, 1.0, 1.0, 1.0), 0.55);
            }
            if y_marker < 1e8 && length(p - vec2<f32>(marker_x, y_marker)) < 3.5 {
                out = vec4<f32>(1.0, 1.0, 1.0, 1.0);
            }
        }
    }
    return vec4<f32>(out.rgb, 1.0);
}
