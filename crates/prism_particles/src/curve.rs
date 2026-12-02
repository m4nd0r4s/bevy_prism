//! [`ParticleCurve`] and [`ParticleGradient`]: the "over life" behaviour of almost every effect, as plain values
//! in Rust and 1D lookup tables on the GPU.
//!
//! ```
//! use bevy::color::LinearRgba;
//! use prism_particles::{ParticleCurve, ParticleGradient};
//!
//! let size = ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)]);
//! assert_eq!(size.sample(0.3), 1.0);
//! assert!((size.sample(0.65) - 0.5).abs() < 1e-6);
//!
//! let fire = ParticleGradient::keys([
//!     (0.0, LinearRgba::new(1.0, 0.9, 0.5, 0.0)),
//!     (0.2, LinearRgba::new(1.0, 0.4, 0.1, 1.0)),
//!     (1.0, LinearRgba::new(0.1, 0.1, 0.1, 0.0)),
//! ]);
//! assert_eq!(fire.sample(0.2), LinearRgba::new(1.0, 0.4, 0.1, 1.0));
//! ```
//!
//! Both are in the prelude: the `Particle` prefix keeps them clear of `bevy::prelude`'s own `Curve`
//! trait and `Gradient` types. The V1 names `Curve` and `Gradient` stay for one release as
//! deprecated type aliases (they still work, with a warning that names the new type):
//!
//! ```
//! #![allow(deprecated)]
//! use prism_particles::{Curve, Gradient, ParticleCurve, ParticleGradient};
//!
//! let old: Curve<f32> = Curve::constant(2.0);
//! let new: ParticleCurve<f32> = old; // the same type
//! assert_eq!(new.sample(0.5), 2.0);
//! let _: ParticleGradient = Gradient::default();
//! ```
//!
//! ```compile_fail
//! #![deny(deprecated)]
//! use prism_particles::Curve; // error: use of deprecated type alias `Curve`
//! let _ = Curve::<f32>::constant(1.0);
//! ```
//!
//! # Representation on the GPU
//!
//! A `#[curve]` or `#[gradient]` field of a [`ParticleModule`](crate::ParticleModule) is **baked
//! into a fixed table of [`LUT_SAMPLES`] (64) samples** at `t = i / 63` and stored in the module's
//! parameters uniform:
//!
//! | Field | In the uniform | Size |
//! |---|---|---|
//! | `#[curve] c: ParticleCurve<f32>` | `array<vec4<f32>, 16>`: four samples per `vec4`, sample `i` at `[i / 4][i % 4]` | 256 B |
//! | `#[curve] c: ParticleCurve<Vec2>` | `array<vec4<f32>, 32>`: two samples per `vec4` (`.xy`, then `.zw`) | 512 B |
//! | `#[curve] c: ParticleCurve<Vec3>` | `array<vec4<f32>, 64>`: one sample per `vec4` (`.xyz`) | 1 KiB |
//! | `#[gradient] g: ParticleGradient` | `array<vec4<f32>, 64>`: one RGBA sample per `vec4` | 1 KiB |
//!
//! (The sizes are for the default 64 samples.)
//!
//! The generated WESL module (`prism_generated::<module>`) has one function per field,
//! `<field>(t: f32) -> f32` for a curve and `<field>(t: f32) -> vec4<f32>` for a gradient, which
//! clamps `t` to `[0, 1]` and interpolates linearly between the two nearest samples
//! (`bevy_prism::particles::over_life::lut_coord`). So changing a curve is a uniform write, never
//! a pipeline rebuild, and a lookup is two uniform reads and a `mix`.
//!
//! Why a uniform and not a texture or a storage buffer: the simulation kernel already uses the
//! 8 storage buffers the WebGPU default allows (decision in the proposal, §2.2), a uniform array
//! needs no extra binding, and 64 samples are plenty for a smooth curve over a particle's life.
//! The sample count is 64 unless the field says `#[curve(samples = N)]` (or `#[gradient(samples =
//! N)]`; a multiple of 4 up to 1024): the table in the uniform and the generated function follow
//! it. A curve of `Vec2` or `Vec3` values (`ParticleCurve<Vec2>`) is baked the same way, one
//! `vec4` per sample (two samples per `vec4` for a `Vec2`), and its generated function returns the
//! `vec2` or `vec3`. All the tables of a module share the params uniform (64 KiB at most).
//!
//! The CPU functions ([`ParticleCurve::sample`], [`ParticleGradient::sample`]) and the table ([`ParticleCurve::bake`],
//! [`ParticleCurve::sample_baked`]) are the reference the GPU is tested against.

use bevy::color::LinearRgba;
use bevy::math::{Vec2, Vec3, Vec4};

/// Samples in a baked curve or gradient unless the field says `samples = N`.
pub const LUT_SAMPLES: usize = 64;

/// The most samples a table can have (`#[curve(samples = N)]`).
pub const MAX_LUT_SAMPLES: usize = 1024;

/// A value a [`ParticleCurve`] can interpolate and bake: `f32`, `Vec2` or `Vec3`.
pub trait CurveValue: Copy + PartialEq + std::fmt::Debug {
    /// Samples a `vec4` of a baked table holds (`4` for an `f32`, `2` for a `Vec2`, `1` for a
    /// `Vec3`).
    const PER_VEC4: usize;
    /// The value `a + (b - a) * f`.
    fn lerp(a: Self, b: Self, f: f32) -> Self;
    /// Whether the value is finite.
    fn is_finite(&self) -> bool;
    /// Stores sample `i` into the table.
    fn store(self, i: usize, out: &mut [Vec4]);
    /// Reads sample `i` of the table.
    fn load(i: usize, table: &[Vec4]) -> Self;
}

impl CurveValue for f32 {
    const PER_VEC4: usize = 4;
    fn lerp(a: Self, b: Self, f: f32) -> Self {
        a + (b - a) * f
    }
    fn is_finite(&self) -> bool {
        f32::is_finite(*self)
    }
    fn store(self, i: usize, out: &mut [Vec4]) {
        out[i / 4][i % 4] = self;
    }
    fn load(i: usize, table: &[Vec4]) -> Self {
        table[i / 4][i % 4]
    }
}

impl CurveValue for Vec2 {
    const PER_VEC4: usize = 2;
    fn lerp(a: Self, b: Self, f: f32) -> Self {
        a + (b - a) * f
    }
    fn is_finite(&self) -> bool {
        Vec2::is_finite(*self)
    }
    fn store(self, i: usize, out: &mut [Vec4]) {
        let v = &mut out[i / 2];
        if i.is_multiple_of(2) {
            v.x = self.x;
            v.y = self.y;
        } else {
            v.z = self.x;
            v.w = self.y;
        }
    }
    fn load(i: usize, table: &[Vec4]) -> Self {
        let v = table[i / 2];
        if i.is_multiple_of(2) {
            Vec2::new(v.x, v.y)
        } else {
            Vec2::new(v.z, v.w)
        }
    }
}

impl CurveValue for Vec3 {
    const PER_VEC4: usize = 1;
    fn lerp(a: Self, b: Self, f: f32) -> Self {
        a + (b - a) * f
    }
    fn is_finite(&self) -> bool {
        Vec3::is_finite(*self)
    }
    fn store(self, i: usize, out: &mut [Vec4]) {
        out[i] = self.extend(0.0);
    }
    fn load(i: usize, table: &[Vec4]) -> Self {
        table[i].truncate()
    }
}

/// The `vec4`s a curve of `T` with `samples` samples takes in the params uniform.
pub const fn curve_vec4s<T: CurveValue>(samples: usize) -> usize {
    samples.div_ceil(T::PER_VEC4)
}

/// A baked [`ParticleCurve`]: four samples per `vec4`.
pub type CurveLut = [Vec4; LUT_SAMPLES / 4];

/// A baked [`ParticleGradient`]: one RGBA sample per `vec4`.
pub type GradientLut = [Vec4; LUT_SAMPLES];

/// How a curve moves between two keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interpolation {
    /// Straight line between keys.
    #[default]
    Linear,
    /// Eases in and out at every key (`smoothstep` of the segment's parameter).
    Smooth,
}

/// A function of `t` in `[0, 1]` (usually the fraction of a particle's life) defined by keys.
///
/// `t` outside the first and last key is clamped to their values. `T` is `f32`, `Vec2` or `Vec3`
/// (a [`CurveValue`]); each can be baked for the GPU.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleCurve<T = f32> {
    keys: Vec<(f32, T)>,
    interpolation: Interpolation,
}

impl<T> ParticleCurve<T> {
    /// The keys, sorted by `t`.
    pub fn key_list(&self) -> &[(f32, T)] {
        &self.keys
    }

    /// How the curve moves between keys.
    pub fn interpolation(&self) -> Interpolation {
        self.interpolation
    }
}

impl Default for ParticleCurve<f32> {
    /// The constant 1: a curve that leaves a value unchanged when multiplied by it.
    fn default() -> Self {
        Self::constant(1.0)
    }
}

impl Default for ParticleCurve<Vec2> {
    /// The constant `(1, 1)`.
    fn default() -> Self {
        Self::constant(Vec2::ONE)
    }
}

impl Default for ParticleCurve<Vec3> {
    /// The constant `(1, 1, 1)`.
    fn default() -> Self {
        Self::constant(Vec3::ONE)
    }
}

impl<T: CurveValue> ParticleCurve<T> {
    /// The same value everywhere.
    pub fn constant(value: T) -> Self {
        Self {
            keys: vec![(0.0, value)],
            interpolation: Interpolation::Linear,
        }
    }

    /// From `a` at `t = 0` to `b` at `t = 1`.
    pub fn linear(a: T, b: T) -> Self {
        Self::keys([(0.0, a), (1.0, b)])
    }

    /// Keys `(t, value)`, in any order (sorted by `t`).
    ///
    /// # Panics
    ///
    /// With no keys, or a non-finite `t` or value.
    pub fn keys(keys: impl IntoIterator<Item = (f32, T)>) -> Self {
        let mut keys: Vec<(f32, T)> = keys.into_iter().collect();
        assert!(
            !keys.is_empty(),
            "ParticleCurve::keys: at least one key is needed"
        );
        assert!(
            keys.iter().all(|(t, v)| t.is_finite() && v.is_finite()),
            "ParticleCurve::keys: keys must be finite"
        );
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            keys,
            interpolation: Interpolation::Linear,
        }
    }

    /// The same curve with another [`Interpolation`].
    pub fn with_interpolation(mut self, interpolation: Interpolation) -> Self {
        self.interpolation = interpolation;
        self
    }

    /// Eased at every key.
    pub fn smooth(self) -> Self {
        self.with_interpolation(Interpolation::Smooth)
    }

    /// The value at `t` (clamped to the first and last key).
    pub fn sample(&self, t: f32) -> T {
        let k = &self.keys;
        if t <= k[0].0 {
            return k[0].1;
        }
        let last = k[k.len() - 1];
        if t >= last.0 {
            return last.1;
        }
        let i = k.partition_point(|(kt, _)| *kt <= t);
        let (a, b) = (k[i - 1], k[i]);
        let mut f = (t - a.0) / (b.0 - a.0);
        if self.interpolation == Interpolation::Smooth {
            f = f * f * (3.0 - 2.0 * f);
        }
        T::lerp(a.1, b.1, f)
    }

    /// Bakes the curve into `out`: `out.len() * T::PER_VEC4` samples at `t = i / (samples - 1)`
    /// (the table a `#[curve(samples = N)]` field holds in the params uniform).
    pub fn bake_into(&self, out: &mut [Vec4]) {
        let samples = out.len() * T::PER_VEC4;
        let denom = samples.saturating_sub(1).max(1) as f32;
        for i in 0..samples {
            self.sample(i as f32 / denom).store(i, out);
        }
    }

    /// What the GPU computes for a table of any size: linear interpolation of the baked `table` at
    /// `t`.
    pub fn sample_table(table: &[Vec4], t: f32) -> T {
        let samples = table.len() * T::PER_VEC4;
        let (i0, i1, f) = lut_coord_n(t, samples);
        T::lerp(T::load(i0, table), T::load(i1, table), f)
    }
}

impl ParticleCurve<f32> {
    /// The 64-sample table the GPU samples by default: values at `t = i / (LUT_SAMPLES - 1)`, four
    /// per `vec4`.
    pub fn bake(&self) -> CurveLut {
        let mut out = [Vec4::ZERO; LUT_SAMPLES / 4];
        self.bake_into(&mut out);
        out
    }

    /// What the GPU computes: linear interpolation of the baked table at `t`. Differs from
    /// [`ParticleCurve::sample`] by at most the curve's variation within one sample step.
    pub fn sample_baked(lut: &CurveLut, t: f32) -> f32 {
        Self::sample_table(lut, t)
    }
}

/// The V1 name of [`ParticleCurve`], for one release.
#[deprecated(note = "renamed to `ParticleCurve` (`bevy::prelude` has its own `Curve` trait)")]
pub type Curve<T = f32> = ParticleCurve<T>;

/// The V1 name of [`ParticleGradient`], for one release.
#[deprecated(note = "renamed to `ParticleGradient`")]
pub type Gradient = ParticleGradient;

/// A color as a function of `t` in `[0, 1]`, defined by keys; interpolated linearly in linear RGB
/// (alpha included).
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleGradient {
    keys: Vec<(f32, LinearRgba)>,
}

impl Default for ParticleGradient {
    /// Opaque white.
    fn default() -> Self {
        Self::constant(LinearRgba::WHITE)
    }
}

impl ParticleGradient {
    /// The same color everywhere.
    pub fn constant(color: LinearRgba) -> Self {
        Self {
            keys: vec![(0.0, color)],
        }
    }

    /// From `a` at `t = 0` to `b` at `t = 1`.
    pub fn linear(a: LinearRgba, b: LinearRgba) -> Self {
        Self::keys([(0.0, a), (1.0, b)])
    }

    /// Keys `(t, color)`, in any order (sorted by `t`).
    ///
    /// # Panics
    ///
    /// With no keys, or a non-finite `t`.
    pub fn keys(keys: impl IntoIterator<Item = (f32, LinearRgba)>) -> Self {
        let mut keys: Vec<(f32, LinearRgba)> = keys.into_iter().collect();
        assert!(
            !keys.is_empty(),
            "ParticleGradient::keys: at least one key is needed"
        );
        assert!(
            keys.iter().all(|(t, _)| t.is_finite()),
            "ParticleGradient::keys: keys must be finite"
        );
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { keys }
    }

    /// The keys, sorted by `t`.
    pub fn key_list(&self) -> &[(f32, LinearRgba)] {
        &self.keys
    }

    /// The color at `t` (clamped to the first and last key).
    pub fn sample(&self, t: f32) -> LinearRgba {
        let k = &self.keys;
        if t <= k[0].0 {
            return k[0].1;
        }
        let last = k[k.len() - 1];
        if t >= last.0 {
            return last.1;
        }
        let i = k.partition_point(|(kt, _)| *kt <= t);
        let (a, b) = (k[i - 1], k[i]);
        let f = (t - a.0) / (b.0 - a.0);
        let (ca, cb) = (to_vec4(a.1), to_vec4(b.1));
        let c = ca + (cb - ca) * f;
        LinearRgba::new(c.x, c.y, c.z, c.w)
    }

    /// Bakes the gradient into `out`: one RGBA sample per entry at `t = i / (out.len() - 1)` (the
    /// table a `#[gradient(samples = N)]` field holds in the params uniform).
    pub fn bake_into(&self, out: &mut [Vec4]) {
        let denom = out.len().saturating_sub(1).max(1) as f32;
        for (i, o) in out.iter_mut().enumerate() {
            *o = to_vec4(self.sample(i as f32 / denom));
        }
    }

    /// The 64-sample table the GPU samples by default: [`LUT_SAMPLES`] RGBA values at
    /// `t = i / (LUT_SAMPLES - 1)`.
    pub fn bake(&self) -> GradientLut {
        let mut out = [Vec4::ZERO; LUT_SAMPLES];
        self.bake_into(&mut out);
        out
    }

    /// What the GPU computes: linear interpolation of the baked table (of any size) at `t`.
    pub fn sample_table(table: &[Vec4], t: f32) -> Vec4 {
        let (i0, i1, f) = lut_coord_n(t, table.len());
        table[i0] + (table[i1] - table[i0]) * f
    }

    /// What the GPU computes: linear interpolation of the baked table at `t`.
    pub fn sample_baked(lut: &GradientLut, t: f32) -> Vec4 {
        Self::sample_table(lut, t)
    }
}

fn to_vec4(c: LinearRgba) -> Vec4 {
    Vec4::new(c.red, c.green, c.blue, c.alpha)
}

/// `(i0, i1, f)`: the two entries of a 64-sample table around `t` and the blend between them. The
/// same arithmetic as `bevy_prism::particles::over_life::lut_coord`.
pub fn lut_coord(t: f32) -> (usize, usize, f32) {
    lut_coord_n(t, LUT_SAMPLES)
}

/// [`lut_coord`] for a table of `samples` samples (`over_life::lut_coord_n` on the GPU).
pub fn lut_coord_n(t: f32, samples: usize) -> (usize, usize, f32) {
    let x = t.clamp(0.0, 1.0) * (samples - 1) as f32;
    let i0 = x as usize;
    (i0, (i0 + 1).min(samples - 1), x - i0 as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_keys_and_clamping() {
        let c = ParticleCurve::keys([(1.0, 0.0), (0.0, 0.2), (0.3, 1.0)]);
        assert_eq!(c.key_list()[0], (0.0, 0.2));
        assert_eq!(c.sample(-1.0), 0.2);
        assert_eq!(c.sample(2.0), 0.0);
        assert_eq!(c.sample(0.3), 1.0);
        assert!((c.sample(0.15) - 0.6).abs() < 1e-6);
        assert_eq!(ParticleCurve::constant(3.0).sample(0.7), 3.0);
        assert_eq!(ParticleCurve::<f32>::default().sample(0.4), 1.0);
    }

    #[test]
    fn smooth_curves_ease_at_the_keys() {
        let lin = ParticleCurve::linear(0.0, 1.0);
        let smooth = ParticleCurve::linear(0.0, 1.0).smooth();
        assert!(smooth.sample(0.1) < lin.sample(0.1));
        assert!(smooth.sample(0.9) > lin.sample(0.9));
        assert!((smooth.sample(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn bake_matches_the_curve_at_the_samples_and_close_between() {
        let c = ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)]);
        let lut = c.bake();
        for i in 0..LUT_SAMPLES {
            let t = i as f32 / (LUT_SAMPLES - 1) as f32;
            assert_eq!(lut[i / 4][i % 4], c.sample(t));
            assert!((ParticleCurve::sample_baked(&lut, t) - c.sample(t)).abs() < 1e-6);
        }
        // Between samples the baked table is the chord of a piecewise-linear curve: exact except
        // across a key.
        for t in [0.01, 0.2, 0.55, 0.9] {
            assert!(
                (ParticleCurve::sample_baked(&lut, t) - c.sample(t)).abs() < 0.02,
                "{t}"
            );
        }
        assert_eq!(ParticleCurve::sample_baked(&lut, 5.0), 0.0);
        assert_eq!(ParticleCurve::sample_baked(&lut, -5.0), 0.2);
    }

    #[test]
    fn gradients_interpolate_all_four_channels() {
        let g = ParticleGradient::keys([
            (1.0, LinearRgba::new(0.0, 0.0, 1.0, 0.0)),
            (0.0, LinearRgba::new(1.0, 0.0, 0.0, 1.0)),
        ]);
        let m = g.sample(0.5);
        assert_eq!(m, LinearRgba::new(0.5, 0.0, 0.5, 0.5));
        let lut = g.bake();
        assert_eq!(lut[0], Vec4::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(lut[LUT_SAMPLES - 1], Vec4::new(0.0, 0.0, 1.0, 0.0));
        let b = ParticleGradient::sample_baked(&lut, 0.5);
        assert!((b - Vec4::new(0.5, 0.0, 0.5, 0.5)).abs().max_element() < 1e-6);
    }

    #[test]
    #[should_panic(expected = "at least one key")]
    fn empty_curves_are_rejected() {
        let _ = ParticleCurve::<f32>::keys([]);
    }
}
