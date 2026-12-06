// firefly_meadow example: seeds the 1M blades once on a jittered grid over the region, on a nearly
// flat meadow (the same `ground` function as examples/firefly_meadow.rs: the fireflies land on the
// plane at y = 0). Clumps of taller grass, a few bare patches.
import prism_generated::seed_meadow::{all, region};
import bevy_prism::random::{pcg2d, u32_to_unit};
import bevy_prism::noise::simplex2;
import meadow::types::Blade;

fn ground(x: f32, z: f32) -> f32 {
    return 0.05 * sin(x * 0.11 + 1.0) * sin(z * 0.09) + 0.02 * sin(x * 0.7 + z * 0.5);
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
    let clump = simplex2(xz * 0.13) * 0.5 + 0.5;
    let meadow_k = smoothstep(0.2, 0.8, simplex2(xz * 0.035 + vec2<f32>(7.0, 3.0)) * 0.5 + 0.5);
    var b: Blade;
    b.position = vec3<f32>(xz.x, ground(xz.x, xz.y), xz.y);
    b.height = (0.24 + 0.5 * clump * (0.4 + 0.6 * meadow_k)) * (0.7 + 0.6 * u32_to_unit(h2.x));
    b.facing = u32_to_unit(h2.y) * 6.2831853;
    b.lean = 0.15 + 0.4 * u32_to_unit(h.x ^ h2.y);
    b.width = 0.028 + 0.022 * u32_to_unit(h.y ^ h2.x);
    b.sway = 0.0;
    b.glow = 0.0;
    all[i] = b;
}
