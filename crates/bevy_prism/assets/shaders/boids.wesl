// Boids on a uniform grid: each pass is a variant (`#[variant] pass: Pass`) of the same kernel.
//   Seed     (RunOnce, 1 thread/boid):  pseudo-random positions and velocities
//   Clear    (1 thread/pixel):          clears the image, the grid and the counter
//   Bin      (1 thread/boid):           adds (n, v, p) of each boid to its cell (atomics)
//   Simulate (1 thread/boid):           alignment + cohesion + separation, moves, draws and counts those in the left half
import prism_generated::boids::{boids, grid, image, inside, dt};
import boids::types::Boid;
// Thread inspector (feature `debug`, Phase 4 §4.4): without the feature, `select_thread`/`watch_*`
// are no-ops and the shader is the same.
import bevy_prism::debug;

const SIZE: f32 = 1024.0;
const GRID: i32 = 64;
const CELL: f32 = 16.0;
const FX: f32 = 16.0; // fixed point for the grid sums

fn hash(x0: u32) -> u32 {
    var x = x0 * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return (x >> 22u) ^ x;
}

fn rand01(seed: u32) -> f32 {
    return f32(hash(seed) & 0xffffffu) / 16777216.0;
}

fn cell_of(p: vec2<f32>) -> vec2<i32> {
    return clamp(vec2<i32>(p / CELL), vec2(0), vec2(GRID - 1));
}

@if(PASS_SEED)
fn run(id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&boids) { return; }
    let p = vec2(rand01(i * 4u), rand01(i * 4u + 1u)) * SIZE;
    let a = rand01(i * 4u + 2u) * 6.2831853;
    boids[i] = Boid(p, vec2(cos(a), sin(a)) * 80.0);
}

@if(PASS_CLEAR)
fn run(id: vec3<u32>) {
    // A soft vignette instead of flat dark: deep indigo, a little lighter toward the middle.
    let q = (vec2<f32>(id.xy) / SIZE - 0.5) * 2.0;
    let glow = exp(-dot(q, q) * 1.6);
    textureStore(image, id.xy, vec4(0.012 + 0.03 * glow, 0.012 + 0.025 * glow, 0.04 + 0.08 * glow, 1.0));
    let k = id.y * u32(SIZE) + id.x;
    if k < arrayLength(&grid) { atomicStore(&grid[k], 0); }
    if k == 0u { atomicStore(&inside[0], 0u); }
}

@if(PASS_BIN)
fn run(id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&boids) { return; }
    let b = boids[i];
    let c = cell_of(b.pos);
    let k = (c.y * GRID + c.x) * 5;
    atomicAdd(&grid[k], 1);
    atomicAdd(&grid[k + 1], i32(b.vel.x * FX));
    atomicAdd(&grid[k + 2], i32(b.vel.y * FX));
    atomicAdd(&grid[k + 3], i32(b.pos.x * FX));
    atomicAdd(&grid[k + 4], i32(b.pos.y * FX));
}

fn cell_sums(c: vec2<i32>) -> vec4<f32> {
    let k = (c.y * GRID + c.x) * 5;
    return vec4(
        f32(atomicLoad(&grid[k + 1])), f32(atomicLoad(&grid[k + 2])),
        f32(atomicLoad(&grid[k + 3])), f32(atomicLoad(&grid[k + 4])),
    ) / FX;
}

@if(PASS_SIMULATE)
fn run(id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&boids) { return; }
    let b = boids[i];
    let c = cell_of(b.pos);
    var n = 0.0;
    var sum = vec4(0.0);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let q = c + vec2(dx, dy);
            if all(q >= vec2(0)) && all(q < vec2(GRID)) {
                n += f32(atomicLoad(&grid[(q.y * GRID + q.x) * 5]));
                sum += cell_sums(q);
            }
        }
    }
    var v = b.vel;
    if n > 1.0 {
        v += (sum.xy / n - v) * 1.2 * dt;          // alignment
        v += (sum.zw / n - b.pos) * 1.0 * dt;      // cohesion
        let own = f32(atomicLoad(&grid[(c.y * GRID + c.x) * 5]));
        let own_center = cell_sums(c).zw / max(own, 1.0);
        v += (b.pos - own_center) * max(own - 20.0, 0.0) * 0.4 * dt; // separation (crowded cell)
    }
    let to_center = vec2(SIZE * 0.5) - b.pos;
    if debug::select_thread(id) {
        debug::watch_f32(0u, n);            // boids in the surrounding 3×3 cells
        debug::watch_vec2(1u, to_center);   // from the boid to the center
    }
    v += (vec2(-to_center.y, to_center.x) * 0.03 + to_center * 0.01) * dt; // swirl
    let s = length(v);
    v = select(vec2(60.0, 0.0), v / s * clamp(s, 40.0, 140.0), s > 1e-3);
    let p = b.pos + v * dt;
    let wrapped = p - floor(p / SIZE) * SIZE;
    boids[i] = Boid(wrapped, v);
    let d = v / max(length(v), 1e-3);
    // A 2 x 2 splat colored by heading (a cosine palette over the angle): single pixels are noise to a
    // video encoder, small blobs of color are not.
    let hue = atan2(d.y, d.x) / 6.2831853;
    let col = 0.6 + 0.4 * cos(6.2831853 * (hue + vec3<f32>(0.0, 0.33, 0.67)));
    let px = vec2<u32>(wrapped);
    let last = u32(SIZE) - 1u;
    for (var oy = 0u; oy < 2u; oy++) {
        for (var ox = 0u; ox < 2u; ox++) {
            textureStore(image, vec2<u32>(min(px.x + ox, last), min(px.y + oy, last)), vec4(col, 1.0));
        }
    }
    if wrapped.x < SIZE * 0.5 { // left half
        atomicAdd(&inside[0], 1u);
    }
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    run(id);
}
