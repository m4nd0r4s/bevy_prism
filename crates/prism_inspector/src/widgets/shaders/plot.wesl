// prism_inspector: gráfico de linhas ou barras (widget `plot`). Até 128 amostras num uniform.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct PlotUniform {
    // x = amostras, y = min, z = max, w = modo (0 linhas, 1 barras)
    params: vec4<f32>,
    color: vec4<f32>,
    background: vec4<f32>,
    samples: array<vec4<f32>, 32>,
}

@group(1) @binding(0) var<uniform> plot: PlotUniform;

fn sample(i: i32) -> f32 {
    let n = i32(plot.params.x);
    let k = clamp(i, 0, max(n - 1, 0));
    return plot.samples[k / 4][k % 4];
}

fn norm(v: f32) -> f32 {
    let lo = plot.params.y;
    let hi = max(plot.params.z, lo + 1e-6);
    return clamp((v - lo) / (hi - lo), 0.0, 1.0);
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let n = plot.params.x;
    var out = plot.background;
    if n < 1.0 {
        return out;
    }
    // y para cima.
    let y = 1.0 - in.uv.y;
    let px = 1.0 / max(in.size.y, 1.0);
    if plot.params.w > 0.5 {
        let i = i32(floor(in.uv.x * n));
        let gap = fract(in.uv.x * n) > 0.85;
        if !gap && y <= norm(sample(i)) {
            out = plot.color;
        }
    } else {
        let fx = in.uv.x * max(n - 1.0, 1.0);
        let i = i32(floor(fx));
        let v = mix(norm(sample(i)), norm(sample(i + 1)), fract(fx));
        let d = abs(y - v);
        if d < 1.5 * px {
            out = plot.color;
        } else if y < v {
            out = mix(plot.background, plot.color, 0.18);
        }
    }
    return out;
}
