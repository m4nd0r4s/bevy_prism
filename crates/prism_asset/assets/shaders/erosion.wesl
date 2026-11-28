// Um passo de erosão hidráulica simplificada num heightmap 64×64 (tests/kernel_preset.rs):
// cada célula perde para o vizinho mais baixo uma parte da diferença, limitada pela água.
struct Params {
    rate: f32,
    iterations: u32,
    rain: vec2<f32>,
}

@group(0) @binding(0) var<storage, read> heights: array<f32>;
@group(0) @binding(1) var<storage, read> water: array<f32>;
@group(0) @binding(2) var<storage, read_write> eroded: array<f32>;
@group(0) @binding(3) var<uniform> params: Params;

const N: u32 = 64u;

fn h(x: i32, y: i32) -> f32 {
    let cx = u32(clamp(x, 0, i32(N) - 1));
    let cy = u32(clamp(y, 0, i32(N) - 1));
    return heights[cy * N + cx];
}

@compute @workgroup_size(64)
fn erode(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= N * N {
        return;
    }
    let x = i32(i % N);
    let y = i32(i / N);
    let here = heights[i];
    let lowest = min(min(h(x - 1, y), h(x + 1, y)), min(h(x, y - 1), h(x, y + 1)));
    let drop = max(here - lowest, 0.0);
    let w = water[i] + params.rain.x;
    var amount = min(drop * params.rate, w * 0.5) * f32(params.iterations) / 50.0;
@if(HIGH_QUALITY) {
    amount = amount * (1.0 - params.rain.y);
}
    eroded[i] = here - amount;
}
