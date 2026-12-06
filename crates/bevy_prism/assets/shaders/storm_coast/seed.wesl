// storm_coast example: seeds the 1M blades once on a jittered grid over the region, on the coast's
// plateau. The terrain is the same function as `coast_height` / `land_dist` in
// examples/support/coast.rs. A blade that falls on the sea, on the cliff's lip or on a bare patch
// gets height 0 and the culling kernel drops it.
import prism_generated::seed_coast::{all, region};
import bevy_prism::random::{pcg2d, u32_to_unit};
import bevy_prism::noise::simplex2;
import coast::types::Blade;

const PLATEAU: f32 = 11.0;
const LIGHTHOUSE: vec2<f32> = vec2<f32>(25.0, -28.0);

fn warp(x: f32, z: f32) -> vec2<f32> {
    return vec2<f32>(
        1.6 * sin(z * 0.21 + 1.1) + 2.4 * sin(z * 0.083) + 0.5 * sin(z * 0.67 + 0.3),
        1.3 * sin(x * 0.19) + 2.0 * sin(x * 0.071 + 2.0) + 0.4 * sin(x * 0.55),
    );
}

fn sd_round_box(p: vec2<f32>, center: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p - center) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn land_dist(x: f32, z: f32) -> f32 {
    let p = vec2<f32>(x, z) + warp(x, z);
    let main_d = p.y - 6.0;
    let right = -sd_round_box(p, vec2<f32>(26.0, -14.0), vec2<f32>(15.0, 21.0), 5.0);
    let left = -sd_round_box(p, vec2<f32>(-42.0, -10.0), vec2<f32>(17.0, 15.0), 6.0);
    return max(max(main_d, right), left);
}

fn coast_height(x: f32, z: f32) -> f32 {
    let d = land_dist(x, z);
    let top = PLATEAU
        + 0.9 * sin(x * 0.12 + 0.7) * sin(z * 0.09)
        + 0.3 * sin(x * 0.35 + z * 0.27)
        + 0.1 * sin(x * 0.9) * sin(z * 1.1)
        + 0.045 * max(z - 6.0, 0.0);
    if d >= 0.0 {
        return top - 1.0 * (1.0 - smoothstep(0.0, 3.0, d));
    }
    let relief = 0.45 * sin(d * 2.3 + z * 0.37) * smoothstep(-6.0, -0.5, d) + 0.3 * sin(d * 5.1 + x * 0.6);
    return max(top - 1.0 + 4.0 * d + relief, -7.0);
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let n = arrayLength(&all);
    if i >= n { return; }
    let grid = u32(round(sqrt(f32(n))));
    let cell = vec2<u32>(i % grid, i / grid);
    let h = pcg2d(cell + vec2<u32>(17u, 91u));
    let h2 = pcg2d(h);
    let jitter = vec2<f32>(u32_to_unit(h.x), u32_to_unit(h.y));
    let xz = region.xy + (vec2<f32>(cell) + jitter) / f32(grid) * (region.zw - region.xy);
    let d = land_dist(xz.x, xz.y);
    let clump = simplex2(xz * 0.11) * 0.5 + 0.5;
    let bare = simplex2(xz * 0.07 + vec2<f32>(5.0, 9.0));
    // Grass thins toward the lip, stops under the lighthouse and on bare patches.
    let present = smoothstep(0.9, 2.6, d) * (1.0 - smoothstep(0.35, 0.65, bare));
    let keep = u32_to_unit(h2.x ^ h2.y) < present && distance(xz, LIGHTHOUSE) > 3.4;
    var b: Blade;
    b.position = vec3<f32>(xz.x, coast_height(xz.x, xz.y), xz.y);
    // Wind-flattened meadow grass: tall, with the clumps standing a little higher.
    b.height = select(0.0, (0.34 + 0.5 * clump) * (0.7 + 0.6 * u32_to_unit(h2.x)), keep);
    b.facing = u32_to_unit(h2.y) * 6.2831853;
    b.lean = 0.2 + 0.4 * u32_to_unit(h.x ^ h2.y);
    b.width = 0.03 + 0.022 * u32_to_unit(h.y ^ h2.x);
    b.sway = 0.0;
    all[i] = b;
}
