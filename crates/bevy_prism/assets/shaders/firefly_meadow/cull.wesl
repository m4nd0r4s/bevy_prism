// firefly_meadow example, PER VIEW (#[view], BeforePrepass): frustum culling, thinning by distance, each
// blade's wind gust and **its glow**, from the `Meadow` global. The glow is the point of the example: the
// global carries the 32 most recent landings (`glows[i]`: xyz, and the level w the CPU decays every frame),
// which the CPU filled from the typed GPU events the fireflies' `on_collide` hook wrote. A blade within
// about a meter of a landing glows, and the material turns that into light.
//
// `stats` (read back by the example's check): [0] the wind strength the kernel saw (bits), [1] the
// blades that did not fit, [2] how many blades glow above 0.25, [3] the sum of every blade's glow x 1000.
import prism_generated::cull_meadow::{all, visible, counts, stats, cap, view, info};
import bevy_prism::globals::meadow::meadow;
import bevy_prism::noise::simplex2;
import bevy_prism::random::{xxhash32, u32_to_unit};
import meadow::types::Blade;

const FAR: f32 = 62.0;
const THIN_FROM: f32 = 9.0;

fn row(m: mat4x4<f32>, i: u32) -> vec4<f32> {
    return vec4<f32>(m[0][i], m[1][i], m[2][i], m[3][i]);
}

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
        atomicStore(&stats[0], bitcast<u32>(meadow.strength));
    }
    var b = all[i];
    let d = distance(b.position, info.camera_position.xyz);
    if d > FAR { return; }
    let keep = 1.0 - 0.9 * smoothstep(THIN_FROM, FAR, d);
    if u32_to_unit(xxhash32(i)) > keep { return; }
    let reach = b.height * (1.0 + meadow.strength) + 0.1;
    if !in_frustum(b.position + vec3<f32>(0.0, b.height * 0.5, 0.0), reach) { return; }
    let gust = simplex2(b.position.xz * 0.07 - meadow.dir * meadow.time * 1.4) * 0.5 + 0.5;
    b.sway = meadow.strength * (0.25 + 0.75 * gust * gust);
    b.width = b.width * min(inverseSqrt(keep), 3.5);
    // The glow: every recent landing lights the blades around it.
    let mid = b.position + vec3<f32>(0.0, b.height * 0.5, 0.0);
    var g = 0.0;
    for (var k = 0u; k < 32u; k++) {
        let e = meadow.glows[k];
        if e.w > 0.005 {
            let off = mid - e.xyz;
            g += e.w * exp(-dot(off, off) * 0.9);
        }
    }
    b.glow = min(g, 2.5);
    let slot = atomicAdd(&counts[info.slot], 1u);
    if slot >= cap {
        atomicAdd(&stats[1], 1u);
        return;
    }
    if b.glow > 0.25 {
        atomicAdd(&stats[2], 1u);
    }
    atomicAdd(&stats[3], u32(b.glow * 1000.0));
    visible[info.slot * cap + slot] = b;
}
