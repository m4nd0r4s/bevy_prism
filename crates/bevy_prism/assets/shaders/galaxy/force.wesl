// Galaxy forces: tiled, softened, O(targets × sources) gravity (G = 1). Each workgroup stages 256
// sources at a time in shared memory; every thread sums them for its own target. `acc.xyz` is the
// acceleration and `acc.w` the potential Σ -m / sqrt(r² + ε²) at the target (without the target's
// own term when the sources are the targets themselves, `skip_self`).
import prism_generated::force::{targets, sources, acc, eps2, n_src, skip_self};

var<workgroup> tile: array<vec4<f32>, 256>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = gid.x;
    let valid = i < arrayLength(&targets);
    var me = vec4<f32>(0.0);
    if valid { me = targets[i]; }
    var a = vec3<f32>(0.0);
    var phi = 0.0;
    let tiles = (n_src + 255u) / 256u;
    for (var t = 0u; t < tiles; t++) {
        let j = t * 256u + li;
        var s = vec4<f32>(0.0);
        if j < n_src { s = sources[j]; }
        tile[li] = s;
        workgroupBarrier();
        for (var k = 0u; k < 256u; k++) {
            let q = tile[k];
            let d = q.xyz - me.xyz;
            let inv = inverseSqrt(dot(d, d) + eps2);
            let m_inv = q.w * inv;
            a += d * (m_inv * inv * inv);
            phi -= m_inv;
        }
        workgroupBarrier();
    }
    if skip_self != 0u {
        phi += me.w * inverseSqrt(eps2);
    }
    if valid {
        acc[i] = vec4<f32>(a, phi);
    }
}
