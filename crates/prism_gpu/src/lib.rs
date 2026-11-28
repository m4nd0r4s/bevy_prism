//! Recursos de GPU do Prism: [`GpuType`], [`GpuBuffer<T>`] (sobre o `ShaderBuffer` do Bevy),
//! [`GpuTexture`], o `SystemParam` [`GpuAssets`] e o readback tipado ([`GpuRead<T>`],
//! [`CpuMirror<T>`]). Ver `docs/phase-1-design.md` §4.
//!
//! # `GpuType`
//!
//! Um `GpuType` é um struct cujo layout Rust (`#[repr(C)]`) é **idêntico** ao layout WGSL, de
//! modo que um `Vec<T>` vai para a GPU com uma cópia de bytes (`bytemuck`). Há duas formas:
//!
//! - `#[derive(GpuType)]` + `#[repr(C)]`: só valida. Se o layout não bater, o erro de compilação
//!   aponta o campo, os offsets e sugere correções.
//! - `#[gpu_type(module = "game::boids", auto_pad)]`: reescreve o struct, insere os campos de
//!   padding (`_padN`) e gera um `const fn new(..)`.
//!
//! ```
//! use bevy::math::Vec3;
//! use prism_gpu::*;
//!
//! #[gpu_type(module = "game::boids", auto_pad)]
//! #[derive(Clone, Copy, Debug)]
//! pub struct Boid {
//!     pub position: Vec3,
//!     pub velocity: Vec3,
//!     pub flags: u32,
//! }
//!
//! assert_eq!(<Boid as GpuLayout>::SIZE, 32);
//! assert_eq!(Boid::GPU_LAYOUT.offsets, [0, 16, 28]);
//! let b = Boid::new(Vec3::X, Vec3::Y, 7);
//! assert!(Boid::wgsl_definitions().contains("velocity: vec3<f32>,  // offset 16"));
//! # let _ = b;
//! ```
//!
//! Layout errado sem `auto_pad` é erro de compilação:
//!
//! ```compile_fail
//! use bevy::math::Vec3;
//! use prism_gpu::GpuType;
//!
//! #[derive(GpuType, Clone, Copy)]
//! #[repr(C)]
//! struct Boid { position: Vec3, velocity: Vec3, flags: u32 } // velocity: offset 12 ≠ 16
//! ```
//!
//! `glam::Mat3` (36 B) não tem equivalente em WGSL (`mat3x3<f32>` tem 48 B):
//!
//! ```compile_fail
//! use bevy::math::Mat3;
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Xform { basis: Mat3 }
//! ```
//!
//! `[Vec3; N]` tem stride 12 em Rust e 16 em WGSL:
//!
//! ```compile_fail
//! use bevy::math::Vec3;
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Pts { p: [Vec3; 4] }
//! ```
//!
//! Em `uniform`, arrays precisam de stride múltiplo de 16:
//!
//! ```compile_fail
//! #[prism_gpu::gpu_type(auto_pad, uniform)]
//! #[derive(Clone, Copy)]
//! struct Cfg { a: f32, weights: [f32; 4] }
//! ```
//!
//! Tipos sem layout WGSL (`f64`, `bool`, ...) também são rejeitados:
//!
//! ```compile_fail
//! #[derive(prism_gpu::GpuType, Clone, Copy)]
//! #[repr(C)]
//! struct S { x: f64 }
//! ```
//!
//! Nomes de campo que são palavras reservadas do WGSL/WESL (`active`, `patch`, `filter`,
//! `loop`, ...) são erro de compilação, com a sugestão de renomear (por exemplo, `active_` ou
//! `is_active`); sem isso o shader só quebraria em runtime. O mesmo vale para os campos de
//! `#[derive(Kernel)]`, `#[derive(MaterialGlobals)]` e `#[derive(SurfaceMaterial)]`:
//!
//! ```compile_fail
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Cell { active: u32, density: f32 }
//! // error: o campo `active` vai para o shader, mas é uma palavra reservada do WGSL/WESL;
//! //        renomeie (por exemplo, `active_` ou `is_active`)
//! ```
//!
//! ```
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Cell { is_active: u32, density: f32 }
//! ```
//!
//! # Uniforms (`AsBindGroup`)
//!
//! O derive gera também `encase::ShaderType`/`ShaderSize`/`WriteInto`/`ReadFrom`/`CreateFrom`
//! por cópia de bytes, então um `GpuType` pode ser usado em `#[uniform]` de um `AsBindGroup`.

#![warn(missing_docs)]

extern crate self as prism_gpu;

mod buffer;
pub mod capabilities;
pub mod globals;
pub mod layout;
mod readback;
pub mod recovery;
mod register;
mod types;

pub use buffer::{BufferElement, GpuAssets, GpuBuffer, GpuBufferDesc, GpuTexture, buffer_element};
pub use capabilities::{ComputeDisabled, ComputeFallback, GpuCapabilities};
pub use globals::{GlobalsBuffer, MaterialGlobals, MaterialGlobalsAppExt};
pub use prism_macros::{GpuType, gpu_type};
pub use readback::{
    CpuMirror, GpuBytesMirror, GpuRead, GpuReadbackCommandsExt, READBACK_RING_SLOTS,
    ReadbackBackend, ReadbackBuilder, ReadbackLatency,
};
pub use recovery::{
    GpuDeviceGeneration, GpuErrorLog, GpuErrorQuarantine, GpuErrorRecord, GpuRecoverySettings,
    GpuRecoveryState, GpuStateLost, RecentDispatches,
};
pub use register::{GpuTypeAppExt, GpuTypeModules};
pub use types::{GpuEnum, GpuLayout, GpuType};

/// Formato de textura (do wgpu), para [`GpuAssets::storage_texture_2d`]/`_3d`.
pub use prism_bevy_compat::render::TextureFormat;

use bevy::prelude::*;

/// Tudo o que é preciso para usar o `prism_gpu`.
pub mod prelude {
    pub use crate::{
        ComputeFallback, CpuMirror, GpuAssets, GpuBuffer, GpuBufferDesc, GpuCapabilities, GpuEnum,
        GpuLayout, GpuRead, GpuReadbackCommandsExt, GpuStateLost, GpuTexture, GpuType,
        GpuTypeAppExt, MaterialGlobals, MaterialGlobalsAppExt, PrismGpuPlugin, TextureFormat,
        gpu_type,
    };
}

#[doc(hidden)]
pub mod __private {
    pub use bytemuck;
    pub use encase;
    pub use prism_shader as shader;
}

/// Plugin dos recursos de GPU do Prism.
///
/// - [`GpuTypeModules`] (módulos WESL dos `GpuType`);
/// - readback ([`ReadbackBackend`], [`ReadbackLatency`]; caminho próprio tolerante a recovery);
/// - [`recovery`]: wrapper do `RenderErrorHandler`, [`GpuStateLost`], `poll` por frame;
/// - [`capabilities`]: [`GpuCapabilities`] e a política [`ComputeFallback`].
pub struct PrismGpuPlugin;

impl Plugin for PrismGpuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GpuTypeModules>()
            .init_resource::<ReadbackLatency>();
        readback::build(app);
        recovery::build(app);
        capabilities::build(app);
    }

    fn finish(&self, app: &mut App) {
        // Estimativa inicial; o caminho do Prism substitui-a pela idade medida.
        let bevy_backend = app
            .world()
            .get_resource::<ReadbackBackend>()
            .is_some_and(|b| *b == ReadbackBackend::Bevy);
        // Medido (tests/readback_latency.rs do prism_test): o caminho do Bevy entrega com 3
        // frames de idade com e sem pipelined rendering; o do Prism, 2 (3 se a GPU atrasa).
        let estimate = if bevy_backend { 3 } else { 2 };
        app.insert_resource(ReadbackLatency(estimate));
        recovery::finish(app);
        capabilities::finish(app);
    }
}
