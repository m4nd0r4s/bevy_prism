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
    /// The value `a * ka + b * kb` (what a Hermite segment and a tangent are made of).
    fn combine(a: Self, ka: f32, b: Self, kb: f32) -> Self;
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
    fn combine(a: Self, ka: f32, b: Self, kb: f32) -> Self {
        a * ka + b * kb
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
    fn combine(a: Self, ka: f32, b: Self, kb: f32) -> Self {
        a * ka + b * kb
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
    fn combine(a: Self, ka: f32, b: Self, kb: f32) -> Self {
        a * ka + b * kb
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

/// How a curve moves between two keys. A curve has one for all its segments
/// ([`ParticleCurve::interpolation`]) and each segment can override it
/// ([`ParticleCurve::with_segment`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interpolation {
    /// Straight line between keys.
    #[default]
    Linear,
    /// Eases in and out at every key (`smoothstep` of the segment's parameter).
    Smooth,
    /// Holds the first key's value until the next key (a staircase).
    Step,
    /// A cubic Hermite spline: the segment leaves the first key with its **out** tangent and
    /// arrives at the second with its **in** tangent (slopes in value per unit of `t`). A key with
    /// no tangent of its own uses the **auto** one, the slope between its neighbours (the first and
    /// last key use the slope of their only segment), which makes a smooth curve through the keys
    /// (it can overshoot between them).
    Hermite,
}

impl Interpolation {
    /// The name `.vfx.ron` and the inspector use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Smooth => "Smooth",
            Self::Step => "Step",
            Self::Hermite => "Hermite",
        }
    }

    /// Every interpolation, in the order the inspector lists them.
    pub const ALL: [Self; 4] = [Self::Linear, Self::Smooth, Self::Step, Self::Hermite];

    /// The interpolation called `name` (see [`name`](Self::name)).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|i| i.name() == name)
    }
}

/// A function of `t` in `[0, 1]` (usually the fraction of a particle's life) defined by keys.
///
/// `t` outside the first and last key is clamped to their values. `T` is `f32`, `Vec2` or `Vec3`
/// (a [`CurveValue`]); each can be baked for the GPU.
///
/// Between keys the curve follows its [`Interpolation`] (linear unless changed), and **each
/// segment** (the stretch from a key to the next) can use another one: a curve can be linear,
/// then hold a value (`Step`), then ease into the last key. A key can also carry **tangents** for
/// the `Hermite` segments on its sides (see [`Interpolation::Hermite`]).
///
/// ```
/// use prism_particles::{Interpolation, ParticleCurve};
///
/// // Rises smoothly, holds, then drops straight down.
/// let c = ParticleCurve::keys([(0.0, 0.0), (0.4, 1.0), (0.6, 1.0), (1.0, 0.0)])
///     .with_segment(0, Interpolation::Smooth)
///     .with_segment(2, Interpolation::Step);
/// assert_eq!(c.sample(0.2), 0.5);
/// assert_eq!(c.sample(0.8), 1.0); // held until the last key
/// assert_eq!(c.sample(1.0), 0.0);
///
/// // A key with its own tangents.
/// let h = ParticleCurve::keys([(0.0, 0.0), (1.0, 1.0)])
///     .with_interpolation(Interpolation::Hermite)
///     .with_tangents(0, 0.0, 0.0)
///     .with_tangents(1, 0.0, 0.0);
/// assert_eq!(h.sample(0.5), 0.5);
/// assert!(h.sample(0.1) < 0.1); // flat at the start, like Smooth
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleCurve<T = f32> {
    keys: Vec<(f32, T)>,
    interpolation: Interpolation,
    /// `segments[i]` overrides the interpolation of the segment from key `i` to key `i + 1`
    /// (always as long as `keys`; the last entry is unused).
    segments: Vec<Option<Interpolation>>,
    /// `tangents[i]` is key `i`'s explicit `(in, out)` slopes (always as long as `keys`).
    tangents: Vec<Option<(T, T)>>,
}

impl<T> ParticleCurve<T> {
    /// The keys, sorted by `t`.
    pub fn key_list(&self) -> &[(f32, T)] {
        &self.keys
    }

    /// How the curve moves between keys, for the segments that do not say otherwise.
    pub fn interpolation(&self) -> Interpolation {
        self.interpolation
    }

    /// The interpolation of the segment from key `i` to key `i + 1` (its own override, else the
    /// curve's).
    pub fn segment_interpolation(&self, i: usize) -> Interpolation {
        self.segments
            .get(i)
            .copied()
            .flatten()
            .unwrap_or(self.interpolation)
    }

    /// The override of the segment from key `i` to key `i + 1`, if it has one.
    pub fn segment_override(&self, i: usize) -> Option<Interpolation> {
        self.segments.get(i).copied().flatten()
    }

    /// Whether any segment has its own interpolation, or any key its own tangents.
    pub fn has_extras(&self) -> bool {
        self.segments.iter().any(Option::is_some) || self.tangents.iter().any(Option::is_some)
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
        Self::keys([(0.0, value)])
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
        let n = keys.len();
        Self {
            keys,
            interpolation: Interpolation::Linear,
            segments: vec![None; n],
            tangents: vec![None; n],
        }
    }

    /// The same curve with another [`Interpolation`] for the segments that have none of their own.
    pub fn with_interpolation(mut self, interpolation: Interpolation) -> Self {
        self.interpolation = interpolation;
        self
    }

    /// The same curve with the segment from key `i` to key `i + 1` using `interpolation` (ignored
    /// for the last key, which has no segment after it).
    pub fn with_segment(mut self, i: usize, interpolation: Interpolation) -> Self {
        self.set_segment(i, Some(interpolation));
        self
    }

    /// Sets (`Some`) or clears (`None`: follow the curve's) the interpolation of the segment from
    /// key `i` to key `i + 1`. Out of range is ignored.
    pub fn set_segment(&mut self, i: usize, interpolation: Option<Interpolation>) {
        if i + 1 < self.keys.len() {
            self.segments[i] = interpolation;
        }
    }

    /// The same curve with key `i`'s explicit tangents: the slope (value per unit of `t`) it
    /// arrives with and the one it leaves with. Only `Hermite` segments use them.
    pub fn with_tangents(mut self, i: usize, in_tangent: T, out_tangent: T) -> Self {
        self.set_tangents(i, Some((in_tangent, out_tangent)));
        self
    }

    /// Sets or clears (`None`: auto) key `i`'s explicit `(in, out)` tangents. Out of range is
    /// ignored.
    pub fn set_tangents(&mut self, i: usize, tangents: Option<(T, T)>) {
        if i < self.keys.len() {
            self.tangents[i] = tangents;
        }
    }

    /// Key `i`'s explicit tangents, `None` for an auto key.
    pub fn explicit_tangents(&self, i: usize) -> Option<(T, T)> {
        self.tangents.get(i).copied().flatten()
    }

    /// The `(in, out)` tangents the `Hermite` segments around key `i` use: its own, or the auto
    /// ones.
    pub fn tangents_at(&self, i: usize) -> (T, T) {
        if let Some(t) = self.explicit_tangents(i) {
            return t;
        }
        let k = &self.keys;
        let n = k.len();
        let slope = |a: usize, b: usize| {
            let dt = k[b].0 - k[a].0;
            if dt.abs() < 1e-9 {
                T::combine(k[a].1, 0.0, k[a].1, 0.0)
            } else {
                T::combine(k[b].1, 1.0 / dt, k[a].1, -1.0 / dt)
            }
        };
        let m = if n < 2 {
            T::combine(k[0].1, 0.0, k[0].1, 0.0)
        } else if i == 0 {
            slope(0, 1)
        } else if i + 1 == n {
            slope(n - 2, n - 1)
        } else {
            slope(i - 1, i + 1)
        };
        (m, m)
    }

    /// Moves key `i` to `(t, value)` without reordering: the caller keeps `t` between the
    /// neighbours' (the editor does). Segment and tangent settings stay with the key.
    pub fn set_key(&mut self, i: usize, t: f32, value: T) {
        if i < self.keys.len() && t.is_finite() && value.is_finite() {
            self.keys[i] = (t, value);
        }
    }

    /// Inserts a key at `t` with `value`, keeping the keys sorted, and returns its index. The new
    /// key takes over the segment settings it splits, and has auto tangents. Prefer
    /// [`insert_on_curve`](Self::insert_on_curve) to add a key that leaves the shape unchanged.
    pub fn insert_key(&mut self, t: f32, value: T) -> usize {
        let at = self.keys.partition_point(|k| k.0 < t);
        let inherited = if at > 0 { self.segments[at - 1] } else { None };
        self.keys.insert(at, (t, value));
        self.segments.insert(at, inherited);
        self.tangents.insert(at, None);
        at
    }

    /// Inserts a key at `t` **on the curve** (its value is the curve's there) and returns its
    /// index. A `Linear` or `Step` segment keeps its shape exactly; a `Hermite` one too (the new
    /// key and its neighbours get the tangents that reproduce the spline, so nothing moves).
    pub fn insert_on_curve(&mut self, t: f32) -> usize {
        let value = self.sample(t);
        let n = self.keys.len();
        let at = self.keys.partition_point(|k| k.0 < t);
        let hermite =
            at > 0 && at < n && self.segment_interpolation(at - 1) == Interpolation::Hermite;
        let pinned = hermite.then(|| {
            let (a, b) = (at - 1, at);
            let (ta, tb) = (self.keys[a].0, self.keys[b].0);
            // The spline's slope at `t`.
            let eps = ((tb - ta) * 1e-3).max(1e-6);
            let lo = self.sample((t - eps).max(ta));
            let hi = self.sample((t + eps).min(tb));
            let span = (t + eps).min(tb) - (t - eps).max(ta);
            let slope = T::combine(hi, 1.0 / span, lo, -1.0 / span);
            (a, b, self.tangents_at(a), self.tangents_at(b), slope)
        });
        let i = self.insert_key(t, value);
        if let Some((a, b, ta, tb, slope)) = pinned {
            self.tangents[a] = Some(ta);
            self.tangents[b + 1] = Some(tb);
            self.tangents[i] = Some((slope, slope));
            // Both halves stay Hermite whatever the curve's default says.
            self.segments[a] = Some(Interpolation::Hermite);
            self.segments[i] = Some(Interpolation::Hermite);
        }
        i
    }

    /// Removes key `i` (with its segment and tangent settings). The last key is never removed (a
    /// curve has at least one): returns whether a key was removed.
    pub fn remove_key(&mut self, i: usize) -> bool {
        if self.keys.len() <= 1 || i >= self.keys.len() {
            return false;
        }
        self.keys.remove(i);
        self.segments.remove(i);
        self.tangents.remove(i);
        true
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
        let dt = b.0 - a.0;
        let f = (t - a.0) / dt;
        match self.segment_interpolation(i - 1) {
            Interpolation::Linear => T::lerp(a.1, b.1, f),
            Interpolation::Smooth => T::lerp(a.1, b.1, f * f * (3.0 - 2.0 * f)),
            Interpolation::Step => a.1,
            Interpolation::Hermite => {
                let m0 = self.tangents_at(i - 1).1;
                let m1 = self.tangents_at(i).0;
                let (f2, f3) = (f * f, f * f * f);
                let ends = T::combine(a.1, 2.0 * f3 - 3.0 * f2 + 1.0, b.1, -2.0 * f3 + 3.0 * f2);
                let slopes = T::combine(m0, (f3 - 2.0 * f2 + f) * dt, m1, (f3 - f2) * dt);
                T::combine(ends, 1.0, slopes, 1.0)
            }
        }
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
    fn each_segment_can_have_its_own_interpolation() {
        let c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])
            .with_segment(0, Interpolation::Step)
            .with_segment(1, Interpolation::Smooth);
        // The first segment holds 0 until the key at 0.5, the second eases down.
        assert_eq!(c.sample(0.25), 0.0);
        assert_eq!(c.sample(0.499), 0.0);
        assert_eq!(c.sample(0.5), 1.0);
        assert!(c.sample(0.6) > 1.0 - 0.2, "eases out of the key");
        assert!((c.sample(0.75) - 0.5).abs() < 1e-6);
        // A segment with no override follows the curve's.
        let d = c.clone().with_interpolation(Interpolation::Smooth);
        assert_eq!(d.segment_interpolation(0), Interpolation::Step);
        assert_eq!(d.segment_interpolation(1), Interpolation::Smooth);
        let mut e = d.clone();
        e.set_segment(0, None);
        assert_eq!(e.segment_interpolation(0), Interpolation::Smooth);
        // The last key has no segment after it.
        e.set_segment(2, Some(Interpolation::Step));
        assert_eq!(e.segment_override(2), None);
        assert!(e.has_extras());
        e.set_segment(1, None);
        assert!(!e.has_extras(), "no extras left: {e:?}");
    }

    #[test]
    fn hermite_uses_the_tangents_and_auto_is_catmull_rom() {
        // Flat tangents at both ends of one segment: the smoothstep shape.
        let h = ParticleCurve::keys([(0.0, 0.0), (1.0, 1.0)])
            .with_interpolation(Interpolation::Hermite)
            .with_tangents(0, 0.0, 0.0)
            .with_tangents(1, 0.0, 0.0);
        let s = ParticleCurve::linear(0.0, 1.0).smooth();
        for t in [0.0, 0.1, 0.3, 0.5, 0.8, 1.0] {
            assert!((h.sample(t) - s.sample(t)).abs() < 1e-6, "{t}");
        }
        // A steep outgoing tangent overshoots and a tangent of 2 starts at that slope.
        let c = ParticleCurve::keys([(0.0, 0.0), (1.0, 1.0)])
            .with_interpolation(Interpolation::Hermite)
            .with_tangents(0, 2.0, 2.0);
        assert!((c.sample(1e-3) - 2e-3).abs() < 1e-4);
        // Auto tangents: three keys on a line stay on the line.
        let line = ParticleCurve::keys([(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)])
            .with_interpolation(Interpolation::Hermite);
        for t in [0.1, 0.25, 0.6, 0.9] {
            assert!((line.sample(t) - t).abs() < 1e-5, "{t}");
        }
        assert_eq!(line.tangents_at(1), (1.0, 1.0));
        assert_eq!(line.explicit_tangents(1), None);
        // Hermite passes through every key.
        let w = ParticleCurve::keys([(0.0, 0.0), (0.3, 1.0), (0.7, -0.5), (1.0, 0.2)])
            .with_interpolation(Interpolation::Hermite);
        for (t, v) in w.key_list().to_vec() {
            assert!((w.sample(t) - v).abs() < 1e-5);
        }
    }

    #[test]
    fn hermite_curves_of_vectors() {
        let c = ParticleCurve::keys([(0.0, Vec2::new(0.0, 1.0)), (1.0, Vec2::new(1.0, 0.0))])
            .with_interpolation(Interpolation::Hermite)
            .with_tangents(0, Vec2::ZERO, Vec2::ZERO)
            .with_tangents(1, Vec2::ZERO, Vec2::ZERO);
        assert!((c.sample(0.5) - Vec2::new(0.5, 0.5)).length() < 1e-6);
        assert!(c.sample(0.1).x < 0.1);
    }

    #[test]
    fn keys_keep_their_settings_through_insert_and_remove() {
        let mut c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])
            .with_segment(1, Interpolation::Step)
            .with_tangents(2, 0.0, 3.0);
        // Inserting into the Step segment: both halves hold.
        let i = c.insert_key(0.75, 1.0);
        assert_eq!(i, 2);
        assert_eq!(c.segment_override(1), Some(Interpolation::Step));
        assert_eq!(c.segment_override(2), Some(Interpolation::Step));
        assert_eq!(
            c.explicit_tangents(3),
            Some((0.0, 3.0)),
            "the tangents moved with the key"
        );
        // Removing a key takes its settings with it.
        assert!(c.remove_key(2));
        assert_eq!(c.explicit_tangents(2), Some((0.0, 3.0)));
        assert_eq!(c.segment_override(1), Some(Interpolation::Step));
        assert!(!ParticleCurve::<f32>::constant(1.0).remove_key(0));
    }

    #[test]
    fn inserting_on_a_curve_does_not_change_its_shape() {
        let before = ParticleCurve::keys([(0.0, 0.0), (0.4, 1.0), (1.0, 0.2)])
            .with_interpolation(Interpolation::Hermite);
        let mut after = before.clone();
        let i = after.insert_on_curve(0.2);
        assert_eq!(i, 1);
        assert!(after.explicit_tangents(i).is_some());
        for k in 0..=50 {
            let t = k as f32 / 50.0;
            assert!(
                (before.sample(t) - after.sample(t)).abs() < 2e-3,
                "t = {t}: {} vs {}",
                before.sample(t),
                after.sample(t)
            );
        }
        // A step and a linear segment too (exactly).
        for mode in [Interpolation::Step, Interpolation::Linear] {
            let before = ParticleCurve::keys([(0.0, 0.0), (1.0, 1.0)]).with_interpolation(mode);
            let mut after = before.clone();
            after.insert_on_curve(0.3);
            for k in 0..=20 {
                let t = k as f32 / 20.0;
                assert!(
                    (before.sample(t) - after.sample(t)).abs() < 1e-6,
                    "{mode:?} {t}"
                );
            }
        }
    }

    #[test]
    fn the_baked_table_follows_steps_and_splines() {
        let c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])
            .with_segment(0, Interpolation::Step)
            .with_segment(1, Interpolation::Hermite);
        let lut = c.bake();
        for i in 0..LUT_SAMPLES {
            let t = i as f32 / (LUT_SAMPLES - 1) as f32;
            assert_eq!(lut[i / 4][i % 4], c.sample(t), "sample {i}");
        }
        // The first half holds 0.
        assert_eq!(lut[0][0], 0.0);
        assert_eq!(lut[7][3], 0.0);
        assert_eq!(lut[8][0], c.sample(32.0 / 63.0));
    }

    #[test]
    fn interpolation_names_round_trip() {
        for i in Interpolation::ALL {
            assert_eq!(Interpolation::from_name(i.name()), Some(i));
        }
        assert_eq!(Interpolation::from_name("Keys"), None);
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
