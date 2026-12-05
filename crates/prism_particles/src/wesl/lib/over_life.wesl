// bevy_prism::particles::over_life — behaviour over a particle's life. `t` is the fraction of the
// life lived (`life01(p)`, in [0, 1]).
//
// Curves and gradients are fields of the module (`#[curve] size_over_life: Curve<f32>`,
// `#[gradient] color_over_life: Gradient`): the derive bakes each to a table (64 samples, or the
// `samples = N` of the field) in the
// parameters uniform and generates one sampling function per field in the module's generated
// WESL (`prism_generated::<module>::size_over_life(t)`), built on `lut_coord`. `curve_sample` and
// `gradient_sample` below sample a table you hold yourself.

const LUT_SAMPLES: u32 = 64u;

// The two table entries around `t` (clamped to [0, 1]) and the blend between them.
struct LutCoord {
    i0: u32,
    i1: u32,
    f: f32,
}

// The same for a table of `n` samples (`#[curve(samples = N)]`).
fn lut_coord_n(t: f32, n: u32) -> LutCoord {
    let x = clamp(t, 0.0, 1.0) * f32(n - 1u);
    let i0 = u32(x);
    return LutCoord(i0, min(i0 + 1u, n - 1u), x - f32(i0));
}

fn lut_coord(t: f32) -> LutCoord {
    return lut_coord_n(t, LUT_SAMPLES);
}

// A baked curve: 64 samples, four per vec4 (sample i at `lut[i / 4][i % 4]`).
fn curve_sample(lut: array<vec4<f32>, 16>, t: f32) -> f32 {
    let c = lut_coord(t);
    return mix(lut[c.i0 >> 2u][c.i0 & 3u], lut[c.i1 >> 2u][c.i1 & 3u], c.f);
}

// A baked gradient: 64 RGBA samples.
fn gradient_sample(lut: array<vec4<f32>, 64>, t: f32) -> vec4<f32> {
    let c = lut_coord(t);
    return mix(lut[c.i0], lut[c.i1], c.f);
}

/// 0 → 1 over the first `fade_in` of the life, 1 → 0 over the last `fade_out`, linear: for alpha.
/// @node(category = "Particle Over Life", name = "Fade In Out", keywords = "alpha, envelope")
/// @param(fade_in, range = 0..1, default = 0.1)
/// @param(fade_out, range = 0..1, default = 0.3)
/// @stage(any)
fn fade_in_out(t: f32, fade_in: f32, fade_out: f32) -> f32 {
    let a = clamp(t / max(fade_in, 1.0e-6), 0.0, 1.0);
    let b = clamp((1.0 - t) / max(fade_out, 1.0e-6), 0.0, 1.0);
    return min(a, b);
}

/// The same shape eased with a smoothstep at both ends: for size, so particles do not pop.
/// @node(category = "Particle Over Life", name = "Scale In Out", keywords = "size, envelope, ease")
/// @param(fade_in, range = 0..1, default = 0.1)
/// @param(fade_out, range = 0..1, default = 0.3)
/// @stage(any)
fn scale_in_out(t: f32, fade_in: f32, fade_out: f32) -> f32 {
    let s = fade_in_out(t, fade_in, fade_out);
    return s * s * (3.0 - 2.0 * s);
}

/// Flipbook frame of a looping animation: `fps` frames per second of `age`, over `frames` frames.
/// @node(category = "Particle Over Life", name = "Flipbook Frame Loop", keywords = "sprite sheet, animation")
/// @param(fps, default = 12.0)
/// @param(frames, default = 16)
/// @stage(any)
fn flipbook_frame(age: f32, fps: f32, frames: u32) -> u32 {
    return u32(max(age * fps, 0.0)) % max(frames, 1u);
}

/// Flipbook frame of an animation that plays once over the whole life.
/// @node(category = "Particle Over Life", name = "Flipbook Frame Over Life", keywords = "sprite sheet, animation")
/// @param(frames, default = 16)
/// @stage(any)
fn flipbook_frame_over_life(t: f32, frames: u32) -> u32 {
    let n = max(frames, 1u);
    return min(u32(clamp(t, 0.0, 1.0) * f32(n)), n - 1u);
}
