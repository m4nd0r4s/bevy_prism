// prism_inspector: the gradient editor's strip (`gradient_editor` widget): the baked 64-sample table
// (what the particle simulation samples, interpolated linearly like `over_life::lut_coord`) over a
// checkerboard, so alpha is visible. Colors are linear; the output goes through the UI's sRGB target.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Strip {
    // x = checker cell (px), y = preview t (< 0: none)
    params: vec4<f32>,
    samples: array<vec4<f32>, 64>,
}

@group(1) @binding(0) var<uniform> strip: Strip;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let x = clamp(in.uv.x, 0.0, 1.0) * 63.0;
    let i0 = min(u32(floor(x)), 63u);
    let i1 = min(i0 + 1u, 63u);
    let c = mix(strip.samples[i0], strip.samples[i1], x - floor(x));
    let cell = floor(in.uv * in.size / strip.params.x);
    var checker = 0.30;
    if (i32(cell.x + cell.y) % 2) == 0 {
        checker = 0.55;
    }
    // Linear checkerboard grays (dim, so an opaque white stop still reads as white).
    let back = vec3<f32>(checker * 0.35);
    var rgb = mix(back, min(max(c.rgb, vec3<f32>(0.0)), vec3<f32>(1.0)), clamp(c.a, 0.0, 1.0));
    if strip.params.y >= 0.0 && abs(in.uv.x * in.size.x - strip.params.y * in.size.x) < 0.75 {
        rgb = mix(rgb, vec3<f32>(1.0), 0.7);
    }
    return vec4<f32>(rgb, 1.0);
}
