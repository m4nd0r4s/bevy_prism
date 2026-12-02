//! The VFX lifecycle layer, over [`prism_particles`]: [`VfxPlayer`] plays an [`EmitterSet`] (one
//! shot, looping, attached; graceful or immediate stop; prewarm, pause, seek), [`VfxCommands`]
//! emits impacts and plays effects from gameplay, and the deprecated [`ParticleEffect`] component
//! is kept for one release as a thin wrapper over a one-instance emitter type, together with the
//! v1 names.
//!
//! The simulation primitive (layouts, modules, curves and gradients, the block library, the
//! arena of each emitter type and `StdParticleMaterial`) lives in `prism_particles` and is
//! re-exported here, so `use prism_vfx::prelude::*` is all an effect needs. Every instance of an
//! emitter type shares one arena and one set of dispatches.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::Spawn; // not in the prelude: `bevy::prelude` has its own `Spawn`
//! use prism_vfx::prelude::*;
//!
//! #[derive(ParticleModule, Asset, TypePath, Clone)]
//! #[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
//! struct Sparks {
//!     #[param] gravity: Vec3,
//!     #[param] drag: f32,
//! }
//!
//! static SPARKS: EmitterType = EmitterType::new("sparks");
//!
//! fn setup(
//!     mut commands: Commands,
//!     mut types: ResMut<ParticleTypes>,
//!     mut sets: ResMut<Assets<EmitterSet>>,
//!     mut effects: ResMut<Assets<Sparks>>,
//! ) {
//!     // An emitter type owns one arena: the module, how it spawns, how it is drawn.
//!     types
//!         .define(
//!             &SPARKS,
//!             Emitter::new(effects.add(Sparks { gravity: Vec3::Y * -9.8, drag: 0.2 }))
//!                 .spawn(Spawn::rate(2_000.0))
//!                 .sort(ParticleSort::BackToFront),
//!         )
//!         .unwrap();
//!     // A player: the entity's transform is the instance's. `commands.play_vfx(handle,
//!     // transform)` plays once and despawns itself when it is over.
//!     commands.spawn((
//!         VfxPlayer::new(sets.add(EmitterSet::single_of(SPARKS))).looping(),
//!         Transform::from_xyz(0.0, 1.0, 0.0),
//!     ));
//! }
//!
//! fn impacts(mut vfx: VfxCommands) {
//!     // From gameplay, with no entity per hit: batched into one spawn dispatch per type.
//!     vfx.emit(&SPARKS, Vec3::new(1.0, 0.0, 2.0), Vec3::Y, 24);
//! }
//!
//! App::new()
//!     .add_plugins(DefaultPlugins)
//!     // + the Prism plugins (`bevy_prism::PrismPlugins` already includes `PrismVfxPlugin`)
//!     .add_vfx_module::<Sparks>()
//!     .add_systems(Startup, setup)
//!     .add_systems(Update, impacts);
//! ```
//!
//! ```wesl
//! // assets/vfx/sparks.wesl
//! import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput};
//! import bevy_prism::particles::random::random3;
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
//! # Migrating from v1 (0.5)
//!
//! | v1 | Now |
//! |---|---|
//! | `#[derive(VfxModule)]`, `#[vfx(..)]` | `#[derive(ParticleModule)]`, `#[particles(..)]` (the old names still compile and warn) |
//! | `VfxMaterial` | `ParticleMaterial` (the old trait still works and warns) |
//! | `VfxSort`, `VfxCollision`, `VfxRender`, `VfxBuffers` | `ParticleSort`, `ParticleCollision`, `ParticleRender`, `ParticleBuffers` (the old names are aliases) |
//! | `ParticleEffect` | `Emitter` + `VfxPlayer` (`ParticleEffect` still works as a deprecated one-instance wrapper) |
//! | WESL `bevy_prism::vfx::*` | unchanged for the default layout; the blocks are in `bevy_prism::particles::*` |
//!
//! The v1 names keep compiling and say what to use instead:
//!
//! ```
//! #![allow(deprecated)]
//! use bevy::prelude::*;
//! use prism_vfx::prelude::*;
//!
//! #[derive(VfxModule, Asset, TypePath, Clone)]
//! #[vfx(shader = "vfx/sparks.wesl", capacity = 8)]
//! struct Old { #[param] gravity: f32 }
//!
//! fn registered<M: ParticleModule>() {}
//! registered::<Old>(); // the same type, the standard layout
//! ```
//!
//! ```compile_fail
//! #![deny(deprecated)]
//! use bevy::prelude::*;
//! use prism_vfx::prelude::*;
//!
//! #[derive(VfxModule, Asset, TypePath, Clone)] // error: use of deprecated macro `VfxModule`
//! #[vfx(shader = "vfx/sparks.wesl", capacity = 8)]
//! struct Old { #[param] gravity: f32 }
//! ```
//!
//! # Boundary
//!
//! Depends only on Prism's public crates, never on `prism_bevy_compat` (`tests/boundary.rs`).

#![warn(missing_docs)]

extern crate self as prism_vfx;

mod bind;
mod effect;
pub mod params;
mod player;
pub mod quality;
pub mod ron;
pub mod save;
pub mod shake;
pub mod tools;
pub mod tracks;
mod vfx;

use bevy::prelude::{App, IntoScheduleConfigs, Plugin, PreUpdate, Resource};

pub use bind::VfxSetParams;
#[allow(deprecated)]
pub use effect::ParticleEffect;
pub use effect::{ParticleEffectStats, VfxRuntime};
pub use params::{ParamDef, ParamSlot, ParamType, ParamValue, VfxParams};
pub use player::{
    EmitterSet, PlayVfx, StopMode, VfxCommands, VfxPart, VfxPlayer, VfxPlayerSystems, VfxSource,
    VfxState, player_instances,
};
pub use prism_macros::VfxModule;
pub use prism_particles::{self as particles, *};
pub use quality::{Lod, QualityLevel, VfxQuality};
pub use ron::{MaterialEntry, VfxError, VfxLoader, VfxMaterialAppExt, VfxRegistries};
pub use shake::{CameraShake, ShakeImpulse};
pub use tracks::{
    CameraShakeTrack, ColorSource, DecalTrack, EventTrack, FlashMaterial, FlashParam, FlashShape,
    FlashSurface, LightTrack, MeshFlashTrack, PostPulseTarget, PostPulseTrack, Scalar, Track,
    TrackCommon, VfxEvent, VfxTrackSystems,
};
pub use vfx::{Vfx, VfxEmitter};

/// The v1 name of [`ParticleSort`].
pub type VfxSort = ParticleSort;
/// The v1 name of [`ParticleCollision`].
pub type VfxCollision = ParticleCollision;
/// The v1 name of [`ParticleRender`].
pub type VfxRender = ParticleRender;
/// The v1 name of [`ParticleBuffers`].
pub type VfxBuffers = ParticleBuffers;
/// The v1 name of [`ParticleCollide`].
pub type VfxCollide = ParticleCollide;
/// The v1 name of [`ParticleSystems`].
pub type VfxSystems = ParticleSystems;
/// The v1 name of [`ParticleInfo`].
#[deprecated(note = "renamed to `ParticleInfo`")]
pub type VfxInfo = ParticleInfo;

/// The v1 name of [`ParticleModule`], kept for one release: every `ParticleModule` is a
/// `VfxModule`.
#[deprecated(note = "renamed to `ParticleModule`")]
pub trait VfxModule: ParticleModule {}

#[allow(deprecated)]
impl<M: ParticleModule> VfxModule for M {}

/// [`App`] extension for registering effect types.
pub trait VfxModuleAppExt {
    /// Registers the module `M` (see [`ParticleModuleAppExt::add_particle_module`]) and the
    /// systems that drive its [`ParticleEffect`]s. Adds [`PrismVfxPlugin`] if missing.
    /// Idempotent.
    fn add_vfx_module<M: ParticleModule>(&mut self) -> &mut Self;

    /// Like [`add_vfx_module`](Self::add_vfx_module), and makes the module nameable from a
    /// `.vfx.ron` (`type: "sparks"`, its Rust type name or its path): the file's `params`,
    /// curves and gradients are applied on top of `M::default()`.
    fn add_vfx_module_data<M: ParticleModule + Default>(&mut self) -> &mut Self;
}

impl VfxModuleAppExt for App {
    fn add_vfx_module_data<M: ParticleModule + Default>(&mut self) -> &mut Self {
        self.add_vfx_module::<M>();
        self.add_particle_module_default::<M>();
        self.world_mut()
            .get_resource_or_init::<VfxRegistries>()
            .add_module(prism_particles::ModuleEntry::of_default::<M>());
        self
    }

    fn add_vfx_module<M: ParticleModule>(&mut self) -> &mut Self {
        if !self.is_plugin_added::<PrismVfxPlugin>() {
            self.add_plugins(PrismVfxPlugin);
        }
        if self.world().contains_resource::<Registered<M>>() {
            return self;
        }
        self.insert_resource(Registered::<M>(std::marker::PhantomData));
        self.add_particle_module::<M>();
        self
    }
}

/// Registration marker of an effect type.
#[derive(Resource)]
struct Registered<M>(std::marker::PhantomData<fn() -> M>);

/// The `prism_vfx` plugin: [`PrismParticlesPlugin`] and the systems that drive
/// [`ParticleEffect`]. Add it after the Prism plugins (`bevy_prism::PrismPlugins` already includes
/// it with the `vfx` feature).
pub struct PrismVfxPlugin;

impl Plugin for PrismVfxPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<PrismParticlesPlugin>() {
            app.add_plugins(PrismParticlesPlugin);
        }
        player::build(app);
        effect::build(app);
        tracks::build(app);
        shake::build(app);
        ron::build(app);
        save::build(app);
        app.init_resource::<VfxSetParams>()
            .add_systems(PreUpdate, bind::apply.before(VfxPlayerSystems::Players));
    }
}

/// The `prism_vfx` user-facing API: everything of `prism_particles` plus the effect layer.
pub mod prelude {
    #[allow(deprecated)]
    pub use crate::ParticleEffect;
    #[allow(deprecated)]
    pub use crate::VfxModule;
    pub use crate::{
        CameraShake, CameraShakeTrack, ColorSource, DecalTrack, EmitterSet, EventTrack,
        FlashMaterial, FlashParam, FlashShape, LightTrack, Lod, MeshFlashTrack, ParamValue,
        ParticleEffectStats, PlayVfx, PostPulseTarget, PostPulseTrack, PrismVfxPlugin,
        QualityLevel, Scalar, StopMode, Track, Vfx, VfxBuffers, VfxCollide, VfxCollision,
        VfxCommands, VfxEmitter, VfxEvent, VfxMaterialAppExt, VfxModuleAppExt, VfxParams, VfxPart,
        VfxPlayer, VfxQuality, VfxRender, VfxSetParams, VfxSort, VfxState,
    };
    pub use prism_particles::prelude::*;
}
