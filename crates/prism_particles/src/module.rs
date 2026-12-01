//! [`ParticleModule`]: the logic of a particle simulation (`spawn()` and `update()` in WESL), its
//! `#[param]` parameters, curves and gradients, and its [`ParticleLayout`].

use bevy::prelude::*;
use prism_gpu::GpuType;

use crate::layout::ParticleLayout;

/// Collision of a module (`#[particles(collide = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleCollide {
    /// No collision.
    #[default]
    None,
    /// Against the prepass depth (and normals) of each camera (`DepthPrepass` + `NormalPrepass`,
    /// `Msaa::Off`). The layout needs a `velocity`.
    Depth,
}

/// Configuration of a module type (from `#[particles(..)]`).
#[derive(Clone, Copy, Debug)]
pub struct ParticleInfo {
    /// Asset path of the module's WESL file.
    pub shader: &'static str,
    /// Maximum particles (alive at the same time).
    pub capacity: u32,
    /// Collision.
    pub collide: ParticleCollide,
    /// Does Prism move `pos += vel * dt` after `update()`? (`integrate = false`: the module does
    /// its own integration; ageing and death stay automatic.)
    pub integrate: bool,
}

/// What kind of lookup table a `#[curve]` or `#[gradient]` field is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LutKind {
    /// `Curve<f32>`: `fn <field>(t: f32) -> f32`.
    Curve,
    /// `Gradient`: `fn <field>(t: f32) -> vec4<f32>`.
    Gradient,
}

/// A particle simulation type: the WESL module with `spawn()`/`update()`, the `#[param]`
/// parameters (`prism_generated::<name>::params`), the curves and gradients, and the layout of
/// the particles it simulates. Implemented by `#[derive(ParticleModule)]`.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_particles::{Curve, Gradient, prelude::*};
///
/// #[derive(ParticleModule, Asset, TypePath, Clone)]
/// #[particles(shader = "vfx/embers.wesl", capacity = 20_000, collide = Depth)]
/// struct Embers {
///     #[param] lift: f32,
///     #[curve] size_over_life: Curve<f32>,
///     #[gradient] color_over_life: Gradient,
/// }
///
/// App::new()
///     .add_plugins((DefaultPlugins, PrismParticlesPlugin))
///     .add_particle_module::<Embers>();
/// ```
///
/// ```wesl
/// // assets/vfx/embers.wesl
/// import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};   // StdParticle layout
/// import bevy_prism::particles::{random::random, shape::cone, forces::curl_noise};
/// import prism_generated::embers::{params, size_over_life, color_over_life};
///
/// fn spawn(in: SpawnInput) -> Particle {
///     var p = in.particle;
///     let s = cone(in.seed, 25.0, 0.2);
///     p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
///     p.vel = s.direction * (1.0 + random(in.seed ^ 3u));
///     p.life = 1.5 + random(in.seed ^ 7u);
///     return p;
/// }
///
/// fn update(in: UpdateInput, p: Particle) -> Particle {
///     var q = p;
///     q.vel.y += params.lift * in.dt;
///     q.vel += curl_noise(q.pos * 0.5, in.time) * 0.3 * in.dt;
///     q.size = size_over_life(life01(q));
///     q.color = color_over_life(life01(q));
///     return q;
/// }
/// ```
pub trait ParticleModule: Asset + Clone {
    /// The attributes of the particles.
    type Layout: ParticleLayout;
    /// The `#[param]` parameters, curves and gradients as a uniform.
    type Params: GpuType + Copy + Send + Sync + 'static;
    /// Name in snake_case (`embers`).
    const NAME: &'static str;
    /// Generated bindings module (`prism_generated::embers`).
    const MODULE: &'static str;
    /// Configuration of the type.
    fn info() -> ParticleInfo;
    /// The current parameters (curves and gradients are baked here).
    fn params(&self) -> Self::Params;
    /// The `#[curve]` and `#[gradient]` fields, in declaration order.
    fn luts() -> Vec<(&'static str, LutKind)> {
        Vec::new()
    }
}
