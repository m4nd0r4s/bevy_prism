// Test kernel for the lookup tables of `#[curve]`/`#[gradient]` (tests/blocks.rs): the by-value
// samplers of `bevy_prism::particles::over_life` on a table held in a buffer. `tables` holds the
// 16 vec4 of a baked curve, then the 64 vec4 of a baked gradient. 5 outputs per input `t`.
import prism_generated::particles_lut::{input, tables, out};
import bevy_prism::particles::over_life::{curve_sample, gradient_sample};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    var curve: array<vec4<f32>, 16>;
    for (var k = 0u; k < 16u; k++) {
        curve[k] = tables[k];
    }
    var grad: array<vec4<f32>, 64>;
    for (var k = 0u; k < 64u; k++) {
        grad[k] = tables[16u + k];
    }
    let t = input[i];
    let o = i * 5u;
    out[o] = curve_sample(curve, t);
    let c = gradient_sample(grad, t);
    out[o + 1u] = c.x;
    out[o + 2u] = c.y;
    out[o + 3u] = c.z;
    out[o + 4u] = c.w;
}
