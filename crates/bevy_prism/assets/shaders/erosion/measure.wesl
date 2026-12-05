// Erosion statistics: every workgroup reduces its 16×16 texels and writes two vec4s to `partials`
// (the CPU adds the workgroups up):
//   [2g]   = (Σ bed, Σ bed², Σ |Laplacian of the bed|, texels)
//   [2g+1] = (Σ q, Σ q², texels with q above the channel level, Σ water)   with q = depth × speed
import prism_generated::measure::{display, vel, partials, q_level};

var<workgroup> red_a: array<vec4<f32>, 256>;
var<workgroup> red_b: array<vec4<f32>, 256>;

fn bed(p: vec2<i32>, n: vec2<i32>) -> f32 {
    return textureLoad(display, vec2<u32>(clamp(p, vec2<i32>(0), n - 1))).x;
}

@compute @workgroup_size(16, 16)
fn main(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
) {
    let n = vec2<i32>(textureDimensions(display));
    let p = vec2<i32>(id.xy);
    var a = vec4<f32>(0.0);
    var b = vec4<f32>(0.0);
    if all(p < n) {
        let s = textureLoad(display, id.xy);
        let h = s.x;
        let lap = bed(p + vec2<i32>(1, 0), n) + bed(p + vec2<i32>(-1, 0), n)
            + bed(p + vec2<i32>(0, 1), n) + bed(p + vec2<i32>(0, -1), n) - 4.0 * h;
        let q = s.y * length(textureLoad(vel, id.xy).xy);
        a = vec4<f32>(h, h * h, abs(lap), 1.0);
        b = vec4<f32>(q, q * q, select(0.0, 1.0, q > q_level), s.y);
    }
    red_a[li] = a;
    red_b[li] = b;
    workgroupBarrier();
    for (var k = 128u; k > 0u; k = k >> 1u) {
        if li < k {
            red_a[li] += red_a[li + k];
            red_b[li] += red_b[li + k];
        }
        workgroupBarrier();
    }
    if li == 0u {
        let g = wid.y * groups.x + wid.x;
        partials[g * 2u] = red_a[0];
        partials[g * 2u + 1u] = red_b[0];
    }
}
