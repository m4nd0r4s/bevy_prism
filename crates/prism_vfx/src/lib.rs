//! GPU particles built only on Prism's public API (dogfooding; `docs/phase-5-design.md` §5): an
//! **effect module** in WESL (`spawn()` and `update()`), a [`ParticleEffect`] component and, per
//! frame, a sequence of GPU dispatches.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_vfx::prelude::*;
//!
//! #[derive(VfxModule, Asset, TypePath, Clone)]
//! #[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
//! struct Sparks {
//!     #[param] gravity: Vec3,
//!     #[param] drag: f32,
//! }
//!
//! fn setup(mut commands: Commands, mut effects: ResMut<Assets<Sparks>>) {
//!     commands.spawn((
//!         ParticleEffect::new(effects.add(Sparks { gravity: Vec3::Y * -9.8, drag: 0.2 }))
//!             .spawn_rate(2_000.0)
//!             .sort(VfxSort::BackToFront),
//!         Transform::from_xyz(0.0, 1.0, 0.0),
//!     ));
//! }
//!
//! App::new()
//!     .add_plugins(DefaultPlugins)
//!     // + the Prism plugins (`bevy_prism::PrismPlugins` already includes `PrismVfxPlugin`)
//!     .add_vfx_module::<Sparks>()
//!     .add_systems(Startup, setup);
//! ```
//!
//! ```wesl
//! // assets/vfx/sparks.wesl
//! import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random3};
//! import prism_generated::sparks;
//! fn spawn(in: SpawnInput) -> Particle {
//!     var p = in.particle;
//!     p.vel = random3(in.seed) * 4.0;
//!     p.life = 1.5;
//!     return p;
//! }
//! fn update(in: UpdateInput, p: Particle) -> Particle {
//!     var q = p;
//!     q.vel += sparks::params.gravity * in.dt;
//!     return q;
//! }
//! ```
//!
//! # Per frame, per effect
//!
//! 1. `FrameStart`: begin (counters), spawns (`spawn_rate` × dt and `burst`, into dead slots),
//!    `update()` on every live particle (`prism_vfx` integrates `pos += vel * dt`, ages and kills
//!    with `age >= life`, rebuilds the dead list and writes death events if some effect is a
//!    child of this one), and the per-event spawns of sub-emitters
//!    ([`ParticleEffect::on_death_of`]: `n` children per parent death, in the same frame).
//! 2. Per camera (`AfterPrepass`), with `collide = Depth` or [`VfxSort::BackToFront`]: collision
//!    against the prepass depth/normal (`bevy_prism::scene::math`) and the sort key.
//! 3. `Compact` of the live ones → split → `RadixSort` (if sorted) → `ArgsFromCount` → instance
//!    gather (indirect) → `GpuInstances::indirect_at` + [`InstancedMaterial`] with the user's
//!    `SurfaceMaterial` ([`VfxRender::billboard`]).
//!
//! # Boundary
//!
//! Depends only on Prism's public crates (`prism_compute`, `prism_gpu`, `prism_shader`,
//! `prism_std`, `prism_instances`, `prism_material`), never on `prism_bevy_compat`
//! (`tests/boundary.rs`).
//!
//! [`InstancedMaterial`]: prism_instances::InstancedMaterial

#![warn(missing_docs)]

extern crate self as prism_vfx;

mod effect;
mod kernels;
pub mod types;

use bevy::prelude::*;
use prism_gpu::GpuType;
use prism_shader::GeneratedModulesAppExt;

pub use effect::{
    ParticleEffect, ParticleEffectStats, VfxBuffers, VfxCollision, VfxMaterial, VfxRender,
    VfxRuntime, VfxSort, VfxSystems,
};
pub use kernels::{sim_asset_path, sim_handle, sim_source, user_module_path};
pub use prism_macros::VfxModule;
pub use types::{KeyId, Particle};

/// Collision of an effect type (`#[vfx(collide = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VfxCollide {
    /// No collision.
    #[default]
    None,
    /// Against the prepass depth (and normals) of each camera (`DepthPrepass` + `NormalPrepass`,
    /// `Msaa::Off`).
    Depth,
}

/// Configuration of an effect type (from `#[vfx(..)]`).
#[derive(Clone, Copy, Debug)]
pub struct VfxInfo {
    /// Asset path of the effect's WESL module.
    pub shader: &'static str,
    /// Maximum particles (alive at the same time).
    pub capacity: u32,
    /// Collision.
    pub collide: VfxCollide,
}

/// An effect type: the WESL module with `spawn()`/`update()` and the `#[param]` parameters
/// (`prism_generated::<name>::params`). Implemented by `#[derive(VfxModule)]`.
pub trait VfxModule: Asset + Clone {
    /// The `#[param]` parameters as a uniform.
    type Params: GpuType + Copy + Default + Send + Sync + 'static;
    /// Name in snake_case (`sparks`).
    const NAME: &'static str;
    /// Generated bindings module (`prism_generated::sparks`).
    const MODULE: &'static str;
    /// Configuration of the type.
    fn info() -> VfxInfo;
    /// The current parameters.
    fn params(&self) -> Self::Params;
}

/// [`App`] extension for registering effect types.
pub trait VfxModuleAppExt {
    /// Registers the effect `M`: the asset, the generated simulation shader, the kernel and the
    /// systems. Adds [`PrismVfxPlugin`] if missing. Idempotent.
    fn add_vfx_module<M: VfxModule>(&mut self) -> &mut Self;
}

impl VfxModuleAppExt for App {
    fn add_vfx_module<M: VfxModule>(&mut self) -> &mut Self {
        if self.world().contains_resource::<effect::Registered<M>>() {
            return self;
        }
        if !self.is_plugin_added::<PrismVfxPlugin>() {
            self.add_plugins(PrismVfxPlugin);
        }
        self.init_asset::<M>();
        self.insert_resource(effect::Registered::<M>::default());
        kernels::register_sim::<M>(self);
        // The user module, loaded right away (the generated shader imports it).
        if let Some(server) = self.world().get_resource::<AssetServer>() {
            let h: Handle<Shader> = server.load(M::info().shader);
            self.world_mut()
                .resource_mut::<effect::UserModules>()
                .0
                .push(h.untyped());
        }
        effect::add_systems::<M>(self);
        self
    }
}

/// The `prism_vfx` plugin: the WESL module `bevy_prism::vfx` (and `bevy_prism::vfx::draw`), the
/// fixed kernels and the systems. Add it after the Prism plugins (`bevy_prism::PrismPlugins`
/// already includes it with the `vfx` feature).
pub struct PrismVfxPlugin;

impl Plugin for PrismVfxPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Assets<Shader>>() {
            use prism_gpu::GpuTypeAppExt;
            app.register_gpu_type::<Particle>()
                .register_gpu_type::<KeyId>()
                .register_wesl_module("bevy_prism::vfx", include_str!("wesl/vfx.wesl"))
                .register_wesl_module("bevy_prism::vfx::draw", include_str!("wesl/draw.wesl"));
        }
        kernels::register_fixed(app);
        effect::build(app);
    }
}

/// The `prism_vfx` user-facing API.
pub mod prelude {
    pub use crate::{
        ParticleEffect, ParticleEffectStats, PrismVfxPlugin, VfxBuffers, VfxCollide, VfxCollision,
        VfxMaterial, VfxModule, VfxModuleAppExt, VfxRender, VfxSort,
    };
}

/// Paths used by the code generated by `#[derive(VfxModule)]`. Not public API.
#[doc(hidden)]
pub mod __private {
    pub use prism_gpu as gpu;
}
