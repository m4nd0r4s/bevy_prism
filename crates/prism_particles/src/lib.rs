//! The GPU particle simulation primitive, built only on Prism's public API (dogfooding;
//! `docs/vfx-particles-proposal.md` §2): a pool of particles with typed attributes, spawned and
//! updated by WESL modules, optionally sorted and collided with the scene depth, and drawn through
//! a `SurfaceMaterial`.
//!
//! | Piece | What it is |
//! |---|---|
//! | [`ParticleLayout`] | The attributes each particle carries. `#[derive(ParticleLayout)]`, the only new derive of the feature (a data derive, like `GpuType`). Decides the hot/cold split and generates the WESL struct. [`StdParticle`] is the default. |
//! | [`ParticleModule`] | The logic: WESL `spawn()` and `update()`, `#[param]` parameters, `#[curve]` and `#[gradient]` fields. `#[derive(ParticleModule)]`. |
//! | [`ParticleCurve`], [`ParticleGradient`] | Over-life behaviour, baked to a 64-sample table on the GPU (see [`curve`]). |
//! | the block library | `bevy_prism::particles::{random, math, shape, forces, over_life, orient, draw}`: small pure WESL functions. |
//! | [`StdParticleMaterial`] | A `SurfaceMaterial` for every renderer: texture, flipbook, blend modes, soft fade, cheap lighting. |
//! | [`Emitter`], [`ParticleTypes`] | An emitter type is a module plus how it spawns ([`Spawn`]), its budget and how it is drawn. Its **arena** (one hot buffer, one cold buffer, one free list, cut into slices) serves every instance of the type with **one dispatch per stage**; an owner (`prism_vfx`'s `VfxPlayer`, or your own system) starts instances and feeds them a clock, a step and a transform. See [`arena`]. |
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::prelude::*;
//!
//! #[derive(ParticleModule, Asset, TypePath, Clone)]
//! #[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
//! struct Sparks {
//!     #[param] gravity: Vec3,
//!     #[param] drag: f32,
//!     #[curve] size_over_life: ParticleCurve<f32>,
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismParticlesPlugin))
//!     .add_particle_module::<Sparks>();
//! ```
//!
//! ```wesl
//! // assets/vfx/sparks.wesl
//! import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};
//! import bevy_prism::particles::random::random_direction;
//! import prism_generated::sparks::{params, size_over_life};
//! fn spawn(in: SpawnInput) -> Particle {
//!     var p = in.particle;
//!     p.vel = random_direction(in.seed) * 4.0;
//!     p.life = 1.5;
//!     return p;
//! }
//! fn update(in: UpdateInput, p: Particle) -> Particle {
//!     var q = p;
//!     q.vel += params.gravity * in.dt;
//!     q.size = size_over_life(life01(q));
//!     return q;
//! }
//! ```
//!
//! # Per frame, per emitter type
//!
//! 1. `FrameStart`: begin (counters), `update()` on every live particle of every instance
//!    (Prism integrates `pos += vel * dt`, ages and kills with `age >= life`, rebuilds each
//!    instance's free list and writes death events if the type has children), the spawns of the
//!    frame's requests (rates, bursts, per-meter, emits) into free slots, and the per-event spawns
//!    of sub-emitters, in the same frame.
//! 2. The draw list ([`Chain`]): an unsorted type compacts and gathers in **one** `build` dispatch
//!    (`FrameStart`); a sorted type or one with collision does it per camera (`AfterPrepass`,
//!    `GpuCommands::per_camera`): the keys or collision kernel compacts and keys, `finish` pads and
//!    publishes the count, `RadixSort` (if sorted), the instance gather; ribbons collect, sort by
//!    order, rekey by id, sort again, gather. The draw is indirect (`GpuInstances::indirect_at` +
//!    `InstancedMaterial`) with the user's `SurfaceMaterial` ([`ParticleRender`]: billboard,
//!    stretched, oriented, mesh, ribbon).
//!
//! # Boundary
//!
//! Depends only on Prism's public crates (`prism_compute`, `prism_gpu`, `prism_shader`,
//! `prism_std`, `prism_instances`, `prism_material`), never on `prism_bevy_compat`
//! (`tests/boundary.rs`).

#![warn(missing_docs)]

extern crate self as prism_particles;

pub mod arena;
pub mod curve;
pub mod debug;
pub mod emitter;
pub mod entity;
pub mod fields;
mod imports;
mod kernels;
pub mod layout;
pub mod library;
pub mod material;
mod mesh_merge;
pub mod mesh_surface;
pub mod module;
pub mod pool;
mod render;
pub mod types;
pub mod world;

use std::marker::PhantomData;

use bevy::asset::UntypedHandle;
use bevy::prelude::*;

pub use arena::{
    DefineError, EventStats, InstanceId, InstanceInput, InstanceReport, MAX_ROWS,
    ParticleDiagnostics, ParticleEvent, ParticleTypes, StartError, TypeCounters, TypeDiagnostics,
};
pub use curve::{Interpolation, LUT_SAMPLES, ParticleCurve, ParticleGradient};
pub use emitter::{Bounds, BudgetPolicy, Collide, Emitter, EmitterType, Spawn, SpawnKind};
pub use entity::{
    Lod, LodCamera, LodView, ParticleEmitter, ParticleEmitterQuality, ParticleEmitterState,
};
pub use fields::{ConstructError, ModuleEntry, ParticleModuleRegistry};
pub use kernels::{
    lut_functions, sim_asset_path, sim_handle, sim_source, user_module_path, world_source,
};
pub use layout::{
    LayoutDesc, LayoutError, LayoutField, ParticleLayout, Role, RoleOffsets, StdParticle,
};
pub use library::LIBRARY;
pub use material::{Flipbook, ParticleLighting, ParticleNormal, StdParticleMaterial};
pub use module::{
    LutKind, LutValue, NeighborPlane, NeighborsInfo, NoEvent, ParticleCollide, ParticleInfo,
    ParticleModule, TextureBinding,
};
pub use pool::{
    Chain, EventKind, ParticleBuffers, ParticleCollision, ParticleDraw, ParticleJobs,
    ParticleRecipes, ParticleSort, ParticleSystems, slice_stride,
};
pub use prism_macros::{ParticleLayout, ParticleModule};
pub use render::{ParticleMaterial, ParticleRender, ParticleShape, RenderInfo, Stretch};
pub use types::{KeyId, Particle};
pub use world::{
    ColliderShape, Falloff, ForceField, ForceKind, ParticleCollider, ParticleLayers,
    ParticleWorldState,
};

/// Registration marker of a module type.
#[derive(Resource)]
struct Registered<M>(PhantomData<fn() -> M>);

/// Handles of the user modules (kept loaded).
#[derive(Resource, Default)]
struct UserModules(Vec<UntypedHandle>);

/// [`App`] extension for registering particle module types.
pub trait ParticleModuleAppExt {
    /// Registers the module `M`: the asset, the layout's WESL modules, the generated simulation
    /// shader and the kernel. Adds [`PrismParticlesPlugin`] if missing. Idempotent.
    ///
    /// # Panics
    ///
    /// If the module's layout has the same name as the module (they would publish the same
    /// `prism_generated::<name>` module), or `collide = Depth` on a layout with no
    /// `#[particle(velocity)]`.
    fn add_particle_module<M: ParticleModule>(&mut self) -> &mut Self;

    /// Like [`add_particle_module`](Self::add_particle_module), and makes the module buildable by
    /// name (a `.vfx.ron` can say `type: "sparks"`): it needs a `Default`, the starting point the
    /// file's `params` are applied to.
    fn add_particle_module_default<M: ParticleModule + Default>(&mut self) -> &mut Self;
}

impl ParticleModuleAppExt for App {
    fn add_particle_module_default<M: ParticleModule + Default>(&mut self) -> &mut Self {
        self.add_particle_module::<M>();
        self.world_mut()
            .get_resource_or_init::<ParticleModuleRegistry>()
            .register_default::<M>();
        self
    }

    fn add_particle_module<M: ParticleModule>(&mut self) -> &mut Self {
        if self.world().contains_resource::<Registered<M>>() {
            return self;
        }
        assert!(
            <M::Layout as ParticleLayout>::MODULE != M::MODULE,
            "module `{}` and its layout `{}` are both `{}`: rename one (`#[particles(name = ..)]` \
             or `#[layout(name = ..)]`)",
            std::any::type_name::<M>(),
            std::any::type_name::<M::Layout>(),
            M::MODULE
        );
        assert!(
            (M::info().collide == ParticleCollide::None && !M::info().colliders)
                || <M::Layout as ParticleLayout>::HAS_VELOCITY,
            "`collide` on `{}` needs a layout with a #[particle(velocity)] field",
            std::any::type_name::<M>()
        );
        if !self.is_plugin_added::<PrismParticlesPlugin>() {
            self.add_plugins(PrismParticlesPlugin);
        }
        self.init_asset::<M>();
        self.insert_resource(Registered::<M>(PhantomData));
        kernels::register_sim::<M>(self);
        kernels::register_world::<M>(self);
        arena::add_systems::<M>(self);
        fields::register::<M>(self);
        // The user module, loaded right away (the generated shader imports it).
        if let Some(server) = self.world().get_resource::<AssetServer>() {
            let h: Handle<Shader> = server.load(M::info().shader);
            self.world_mut()
                .resource_mut::<UserModules>()
                .0
                .push(h.clone().untyped());
            self.world_mut()
                .get_resource_or_init::<imports::UserModuleChecks>()
                .0
                .push(imports::UserModuleCheck::of::<M>(h));
        }
        self
    }
}

/// The `prism_particles` plugin: the WESL library (`bevy_prism::particles::*` and the v1 module
/// `bevy_prism::vfx`), the fixed kernels and the frame recording. Add it after the Prism plugins
/// (`bevy_prism::PrismPlugins` already includes it with the `vfx` feature).
pub struct PrismParticlesPlugin;

impl Plugin for PrismParticlesPlugin {
    fn build(&self, app: &mut App) {
        // The components a scene or an editor holds (`registry.schema`, prism-az1.100).
        app.register_type::<ParticleEmitter>()
            .register_type::<ParticleCollider>()
            .register_type::<ForceField>()
            .register_type::<ParticleDraw>()
            .register_type::<ColliderShape>()
            .register_type::<ForceKind>()
            .register_type::<Falloff>()
            .register_type::<ParticleLayers>()
            .register_type::<Lod>();
        app.init_resource::<UserModules>();
        app.init_resource::<imports::UserModuleChecks>();
        app.add_systems(Update, imports::check_user_imports);
        if app.world().contains_resource::<Assets<Shader>>() {
            use prism_gpu::GpuTypeAppExt;
            app.register_gpu_type::<Particle>()
                .register_gpu_type::<types::ParticleInstance>()
                .register_gpu_type::<KeyId>();
            library::register(app);
            // The standard layout is `bevy_prism::vfx`.
            kernels::register_layout::<StdParticle>(app);
        }
        kernels::register_fixed(app);
        kernels::embed_shader(
            app,
            "prism_particles/std_particle.wesl",
            include_str!("wesl/std_particle.wesl"),
        );
        pool::build(app);
        world::build(app);
        entity::build(app);
        mesh_merge::build(app);
        arena::build(app);
        debug::build(app);
        // `StdParticleMaterial` is a `SurfaceMaterial` like any other; with the material plugin
        // present it is ready to use (no `add_surface_material` call needed).
        if app.is_plugin_added::<prism_material::PrismMaterialPlugin>()
            && app.world().contains_resource::<Assets<Shader>>()
        {
            use prism_material::prelude::SurfaceMaterialAppExt;
            app.add_surface_material::<StdParticleMaterial>();
        }
    }
}

/// The `prism_particles` user-facing API.
pub mod prelude {
    // `Spawn` is not here on purpose: `bevy::prelude` has its own `Spawn` (the ECS relationship
    // helper), and two glob imports of one name are ambiguous. Import it explicitly
    // (`use bevy_prism::particles::Spawn`), which takes precedence over both globs.
    pub use crate::{
        Bounds, BudgetPolicy, Collide, Emitter, EmitterType, Falloff, Flipbook, ForceField,
        Interpolation, ParticleBuffers, ParticleCollide, ParticleCollider, ParticleCollision,
        ParticleCurve, ParticleDiagnostics, ParticleEmitter, ParticleEvent, ParticleGradient,
        ParticleLayers, ParticleLayout, ParticleLighting, ParticleMaterial, ParticleModule,
        ParticleModuleAppExt, ParticleNormal, ParticleRender, ParticleShape, ParticleSort,
        ParticleTypes, PrismParticlesPlugin, StdParticle, StdParticleMaterial, Stretch,
    };
    pub use bevy::color::LinearRgba;
}

/// Paths used by the code generated by `#[derive(ParticleLayout)]` and
/// `#[derive(ParticleModule)]`. Not public API.
#[doc(hidden)]
pub mod __private {
    pub use bevy::asset::Handle;
    pub use bevy::image::Image;
    pub use bevy::math::{Vec2, Vec3, Vec4};
    pub use bevy::mesh::Mesh;
    pub use prism_gpu as gpu;
    pub use prism_material as material;
}
