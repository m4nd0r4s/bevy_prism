// prism_inspector: the gradient editor's strip (`gradient_editor` widget): the baked 64-sample table
// (what the particle simulation samples, interpolated linearly like `over_life::lut_coord`) over a
// checkerboard, so alpha is visible. Colors are linear; the output goes through the UI's sRGB target.
import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Strip {
    // x = checker cell (px), y = preview t (< 0: none), z = exposure (a multiplier, 2^EV),
    // w = mark clipped parts with an orange band (> 0.5)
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
    let lit = max(c.rgb, vec3<f32>(0.0)) * strip.params.z;
    var rgb = mix(back, min(lit, vec3<f32>(1.0)), clamp(c.a, 0.0, 1.0));
    // HDR: the strip can only show 0 to 1, so a part above 1 gets an orange band along the top.
    let clipped = max(lit.r, max(lit.g, lit.b)) > 1.0 && c.a > 0.0;
    if strip.params.w > 0.5 && clipped && in.uv.y * in.size.y < 4.0 {
        rgb = vec3<f32>(1.0, 0.26, 0.01);
    }
    if strip.params.y >= 0.0 && abs(in.uv.x * in.size.x - strip.params.y * in.size.x) < 0.75 {
        rgb = mix(rgb, vec3<f32>(1.0), 0.7);
    }
    return vec4<f32>(rgb, 1.0);
}
