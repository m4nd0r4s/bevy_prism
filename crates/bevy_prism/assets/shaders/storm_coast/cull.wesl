// storm_coast example, PER VIEW (#[view], BeforePrepass): frustum culling, thinning by distance and
// each blade's wind gust, from the `Wind` global (the same one the sea, the rain's force field and the
// material read). Visible blades go to this view's list (`visible[slot * cap ..]`), counted in
// `counts[slot]` (the instance count of the per-view indirect draw).
//
// `stats` (read back by the example's check): [0] the wind strength the kernel saw (bits), [1] the
// blades that did not fit, [2] the sum of the blades' sway (x 1000), [3] how many blades.
import prism_generated::cull_coast::{all, visible, counts, stats, cap, view, info};
import bevy_prism::globals::wind::wind;
import bevy_prism::noise::simplex2;
import bevy_prism::random::{xxhash32, u32_to_unit};
import coast::types::Blade;

const FAR: f32 = 95.0;
const THIN_FROM: f32 = 16.0;

fn row(m: mat4x4<f32>, i: u32) -> vec4<f32> {
    return vec4<f32>(m[0][i], m[1][i], m[2][i], m[3][i]);
}

// Sphere (c, r) inside the frustum (reversed Z, no far plane).
fn in_frustum(c: vec3<f32>, r: f32) -> bool {
    let m = view.clip_from_world;
    let r0 = row(m, 0u);
    let r1 = row(m, 1u);
    let r3 = row(m, 3u);
    let planes = array<vec4<f32>, 5>(r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - row(m, 2u));
    for (var k = 0; k < 5; k++) {
        let p = planes[k];
        if dot(p.xyz, c) + p.w < -r * length(p.xyz) {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&all) || info.slot >= arrayLength(&counts) { return; }
    if i == 0u {
        atomicStore(&stats[0], bitcast<u32>(wind.strength));
    }
    var b = all[i];
    if b.height <= 0.0 { return; }
    let d = distance(b.position, info.camera_position.xyz);
    if d > FAR { return; }
    // Far away keep a fraction of the blades (stable: hash of the index) and widen the ones that stay.
    let keep = 1.0 - 0.9 * smoothstep(THIN_FROM, FAR, d);
    if u32_to_unit(xxhash32(i)) > keep { return; }
    let reach = b.height * (1.0 + wind.strength) + 0.1;
    if !in_frustum(b.position + vec3<f32>(0.0, b.height * 0.5, 0.0), reach) { return; }
    // Gusts run through the grass downwind: noise advected by the wind.
    let gust = simplex2(b.position.xz * 0.055 - wind.dir * wind.time * 5.0) * 0.5 + 0.5;
    b.sway = wind.strength * (0.25 + 0.9 * gust * gust);
    b.width = b.width * min(inverseSqrt(keep), 4.0);
    let k = atomicAdd(&counts[info.slot], 1u);
    if k >= cap {
        atomicAdd(&stats[1], 1u);
        return;
    }
    atomicAdd(&stats[2], u32(b.sway * 1000.0));
    atomicAdd(&stats[3], 1u);
    visible[info.slot * cap + k] = b;
}
