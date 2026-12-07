//! Prism's umbrella crate: [`PrismPlugins`] and the [`prelude`] with the user-facing API of every crate.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use bevy_prism::prelude::*;
//!
//! #[derive(Kernel, Clone)]
//! #[kernel(shader = "shaders/double.wesl", entry = "main")]
//! struct Double {
//!     #[storage(read_write)]
//!     data: GpuBuffer<f32>,
//! }
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets) {
//!     let data = gpu.buffer(vec![1.0f32; 1024]);
//!     commands.spawn((Double { data: data.clone() }, Dispatch::per_element(&data), RunOnce));
//!     commands.spawn(CpuMirror::new(&data));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismPlugins))
//!     .add_kernel::<Double>()
//!     .add_systems(Startup, setup)
//!     .run();
//! ```
//!
//! See `docs/proposal.md` and `docs/phase-1-design.md` at the repository root.

#![warn(missing_docs)]

extern crate self as bevy_prism;

use bevy::app::{PluginGroup, PluginGroupBuilder};

pub mod example;
mod headless;

/// The Rust blocks of `docs/guide/contracts.md` are doctests, so the guide cannot drift from the API.
#[cfg(all(doctest, feature = "vfx"))]
#[doc = include_str!("../../../docs/guide/contracts.md")]
struct ContractsGuide;

#[cfg(all(feature = "vfx", feature = "graph"))]
mod graph_hosts;

pub use headless::PrismHeadlessPlugin;

/// Materials as data: `.mat.ron`, `DynamicSurfaceMaterial`, save-back (`assets` feature).
#[cfg(feature = "assets")]
pub use prism_asset as asset;
pub use prism_compute as compute;
/// Shader debugging (`prism_debug`): `bevy_prism::debug` in WESL, pixel and thread inspectors,
/// view modes and the NaN/Inf detector. Anything that costs GPU time only with the `debug` feature.
pub use prism_debug as debug;
pub use prism_gpu as gpu;
/// Inspector (`inspector` feature): Feathers panels, error overlay, UI-less model.
#[cfg(feature = "inspector")]
pub use prism_inspector as inspector;
/// UI-less inspector model (`inspector` feature): the same path as the UI, for tests.
#[cfg(feature = "inspector")]
pub use prism_inspector_core as inspector_core;
pub use prism_instances as instances;
/// Surface materials (`prism_material`): the `bevy_prism::surface@1` contract and templates.
pub use prism_material as material;
/// The GPU particle simulation primitive (`prism_particles`, `vfx` feature):
/// `#[derive(ParticleLayout)]`, `#[derive(ParticleModule)]`, `ParticleCurve`, `ParticleGradient`, the WESL block
/// library `bevy_prism::particles::*` and `StdParticleMaterial`.
#[cfg(feature = "vfx")]
pub use prism_particles as particles;
pub use prism_shader as shader;
/// Ready-made algorithms (`prism_std`): scan, reduce, sort, compact, histogram, image. The name
/// avoids confusion with Rust's `std`: `bevy_prism::std_algos::scan::ExclusiveSum`.
pub use prism_std as std_algos;
/// VFX (`prism_vfx`, `vfx` feature): the `ParticleEffect` emitter component over `prism_particles`.
#[cfg(feature = "vfx")]
pub use prism_vfx as vfx;

/// Prism's plugins: [`PrismShaderPlugin`](prism_shader::PrismShaderPlugin),
/// [`PrismGpuPlugin`](prism_gpu::PrismGpuPlugin),
/// [`PrismComputePlugin`](prism_compute::PrismComputePlugin),
/// [`PrismInstancesPlugin`](prism_instances::PrismInstancesPlugin),
/// [`PrismStdPlugin`](prism_std::PrismStdPlugin) and
/// [`PrismMaterialPlugin`](prism_material::PrismMaterialPlugin); with the `vfx` feature (default),
/// `PrismVfxPlugin` (which adds `PrismParticlesPlugin`); with the `inspector` feature, also
/// `InspectorPlugin` (`F12`). Add them after `DefaultPlugins`.
///
/// ```no_run
/// use bevy::prelude::*;
/// use bevy_prism::prelude::*;
///
/// App::new()
///     // Optional: turns off the mirror of generated modules in `target/prism/wesl`.
///     .insert_resource(bevy_prism::shader::PrismShaderSettings { mirror_dir: None })
///     .add_plugins((DefaultPlugins, PrismPlugins))
///     .run();
/// ```
///
/// **Without the inspector.** With the `inspector` feature the group includes
/// `bevy_prism::inspector::InspectorPlugin` (`F12` opens it). A host that decides when the shell
/// exists, or never wants it, takes it out of the group (Bevy's own
/// `PluginGroupBuilder::disable`) and adds it itself, later and with its own pages
/// (`bevy_prism::inspector::shell::RegisterPage`), or not at all. The inspector reads Prism's
/// shader errors, so it needs the rest of the group first:
///
/// ```ignore
/// use bevy::prelude::*;
/// use bevy_prism::PrismPlugins;
/// use bevy_prism::inspector::InspectorPlugin;
///
/// App::new()
///     .add_plugins(DefaultPlugins)
///     .add_plugins(PrismPlugins.build().disable::<InspectorPlugin>())
///     // The host's own moment (or never): `.add_plugins(InspectorPlugin)`.
///     .run();
/// ```
pub struct PrismPlugins;

impl PluginGroup for PrismPlugins {
    fn build(self) -> PluginGroupBuilder {
        let g = PluginGroupBuilder::start::<Self>()
            .add(prism_shader::PrismShaderPlugin)
            .add(prism_gpu::PrismGpuPlugin)
            .add(prism_compute::PrismComputePlugin)
            .add(prism_instances::PrismInstancesPlugin)
            .add(prism_std::PrismStdPlugin)
            .add(prism_material::PrismMaterialPlugin);
        #[cfg(feature = "vfx")]
        let g = g.add(prism_vfx::PrismVfxPlugin);
        // The particle modules a `kind: Particle` graph can be written for.
        #[cfg(all(feature = "vfx", feature = "graph"))]
        let g = g.add(graph_hosts::PrismGraphHostsPlugin);
        // `inspector` feature: panels (F12), error overlay and view mode cycling (F5).
        #[cfg(feature = "inspector")]
        let g = g.add(prism_inspector::InspectorPlugin);
        g
    }
}

/// The user-facing API of every Prism crate.
pub mod prelude {
    pub use crate::{PrismHeadlessPlugin, PrismPlugins, std_algos};
    #[cfg(feature = "assets")]
    pub use prism_asset::prelude::*;
    pub use prism_compute::prelude::*;
    pub use prism_debug::prelude::*;
    pub use prism_gpu::prelude::*;
    pub use prism_gpu::{GpuTexture, GpuType, GpuTypeAppExt};
    pub use prism_instances::prelude::*;
    pub use prism_material::prelude::*;
    pub use prism_shader::{
        GeneratedModulesAppExt, PrismShaderPlugin, ShaderDiagnostic, ShaderError, ShaderWatchAppExt,
    };
    #[cfg(feature = "vfx")]
    pub use prism_vfx::prelude::*;
}

/// Paths used by the code generated by Prism's macros (`prism_macros`). Not public API.
///
/// In a crate that depends on `bevy_prism`, the derive uses these paths:
///
/// ```
/// use bevy_prism::__private::gpu::{GpuLayout, GpuType};
///
/// #[derive(GpuType, Clone, Copy)]
/// #[repr(C)]
/// struct S { x: f32, y: u32 }
///
/// assert_eq!(<S as GpuLayout>::SIZE, 8);
/// ```
#[doc(hidden)]
pub mod __private {
    pub use prism_compute as compute;
    pub use prism_gpu as gpu;
    pub use prism_material as material;
    #[cfg(feature = "vfx")]
    pub use prism_particles as particles;
    pub use prism_shader as shader;
    #[cfg(feature = "vfx")]
    pub use prism_vfx as vfx;
}
