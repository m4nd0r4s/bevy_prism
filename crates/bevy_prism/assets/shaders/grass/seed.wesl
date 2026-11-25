// Exemplo grass: semeia uma vez as 1M lâminas numa grade 1000×1000 com jitter, sobre o terreno
// (a mesma `terrain_height` do Rust). Altura em touceiras (simplex), direção e inclinação
// aleatórias.
import prism_generated::seed_grass::{all, side};
import bevy_prism::random::{pcg2d, u32_to_unit};
import bevy_prism::noise::simplex2;
import grass::types::Blade;

fn terrain_height(x: f32, z: f32) -> f32 {
    return 1.6 * sin(x * 0.045 + 1.3) * sin(z * 0.05 + 0.4)
        + 0.7 * sin(x * 0.11 - z * 0.07)
        + 0.25 * sin(x * 0.31 + z * 0.23);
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
    let xz = ((vec2<f32>(cell) + jitter) / f32(grid) - 0.5) * side;
    let clump = simplex2(xz * 0.09) * 0.5 + 0.5;
    let meadow = smoothstep(0.25, 0.75, simplex2(xz * 0.021 + vec2<f32>(7.0, 3.0)) * 0.5 + 0.5);
    var b: Blade;
    b.position = vec3<f32>(xz.x, terrain_height(xz.x, xz.y), xz.y);
    b.height = (0.22 + 0.5 * clump * (0.4 + 0.6 * meadow)) * (0.7 + 0.6 * u32_to_unit(h2.x));
    b.facing = u32_to_unit(h2.y) * 6.2831853;
    b.lean = 0.15 + 0.45 * u32_to_unit(h.x ^ h2.y);
    b.width = 0.03 + 0.025 * u32_to_unit(h.y ^ h2.x);
    b.sway = 0.0;
    all[i] = b;
}
