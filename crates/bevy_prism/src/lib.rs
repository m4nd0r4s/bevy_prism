//! Umbrella crate do Prism: [`PrismPlugins`] e o [`prelude`] com a API de uso de todas as crates.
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
//! Ver `docs/proposal.md` e `docs/phase-1-design.md` na raiz do repositório.

#![warn(missing_docs)]

extern crate self as bevy_prism;

use bevy::app::{PluginGroup, PluginGroupBuilder};

pub mod example;
mod headless;

pub use headless::PrismHeadlessPlugin;

/// Materiais como dados: `.mat.ron`, `DynamicSurfaceMaterial`, save-back (feature `assets`).
#[cfg(feature = "assets")]
pub use prism_asset as asset;
pub use prism_compute as compute;
/// Debug nos shaders (`prism_debug`): `bevy_prism::debug` no WESL, inspetores de pixel e de
/// thread, modos de visualização e detector de NaN/Inf. O que custa GPU só com a feature `debug`.
pub use prism_debug as debug;
pub use prism_gpu as gpu;
/// Inspector (feature `inspector`): painéis em Feathers, overlay de erros, modelo sem UI.
#[cfg(feature = "inspector")]
pub use prism_inspector as inspector;
/// Modelo do inspector sem UI (feature `inspector`): o mesmo caminho da UI, para testes.
#[cfg(feature = "inspector")]
pub use prism_inspector_core as inspector_core;
pub use prism_instances as instances;
/// Surface materials (`prism_material`): contrato `bevy_prism::surface@1` e templates.
pub use prism_material as material;
pub use prism_shader as shader;
/// Algoritmos prontos (`prism_std`): scan, reduce, sort, compact, histograma, imagem. O nome
/// evita confundir com o `std` do Rust: `bevy_prism::std_algos::scan::ExclusiveSum`.
pub use prism_std as std_algos;
/// Partículas na GPU (`prism_vfx`, feature `vfx`): `ParticleEffect`, `#[derive(VfxModule)]`.
#[cfg(feature = "vfx")]
pub use prism_vfx as vfx;

/// Os plugins do Prism: [`PrismShaderPlugin`](prism_shader::PrismShaderPlugin),
/// [`PrismGpuPlugin`](prism_gpu::PrismGpuPlugin) e
/// [`PrismComputePlugin`](prism_compute::PrismComputePlugin),
/// [`PrismInstancesPlugin`](prism_instances::PrismInstancesPlugin),
/// [`PrismStdPlugin`](prism_std::PrismStdPlugin) e
/// [`PrismMaterialPlugin`](prism_material::PrismMaterialPlugin); com a feature `vfx` (padrão), o
/// `PrismVfxPlugin`; com a feature `inspector`, também o `InspectorPlugin` (`F12`). Adicione depois dos `DefaultPlugins`.
///
/// ```no_run
/// use bevy::prelude::*;
/// use bevy_prism::prelude::*;
///
/// App::new()
///     // Opcional: desliga o espelho dos módulos gerados em `target/prism/wesl`.
///     .insert_resource(bevy_prism::shader::PrismShaderSettings { mirror_dir: None })
///     .add_plugins((DefaultPlugins, PrismPlugins))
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
        // Feature `inspector`: painéis (F12), overlay de erros e ciclo de modos (F5).
        #[cfg(feature = "inspector")]
        let g = g.add(prism_inspector::InspectorPlugin);
        g
    }
}

/// API de uso de todas as crates do Prism.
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

/// Caminhos usados pelo código gerado pelas macros do Prism (`prism_macros`). Não é API pública.
///
/// Numa crate que depende de `bevy_prism`, o derive usa estes caminhos:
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
    pub use prism_shader as shader;
    #[cfg(feature = "vfx")]
    pub use prism_vfx as vfx;
}
