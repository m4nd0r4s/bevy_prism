//! Prism's GPU resources: [`GpuType`], [`GpuBuffer<T>`] (over Bevy's `ShaderBuffer`),
//! [`GpuTexture`], the [`GpuAssets`] `SystemParam` and typed readback ([`GpuRead<T>`],
//! [`CpuMirror<T>`]). See `docs/phase-1-design.md` §4.
//!
//! # `GpuType`
//!
//! A `GpuType` is a struct whose Rust layout (`#[repr(C)]`) is **identical** to the WGSL layout,
//! so a `Vec<T>` goes to the GPU with a byte copy (`bytemuck`). There are two forms:
//!
//! - `#[derive(GpuType)]` + `#[repr(C)]`: only validates. If the layout doesn't match, the
//!   compile error points at the field, the offsets and suggests fixes.
//! - `#[gpu_type(module = "game::boids", auto_pad)]`: rewrites the struct, inserts the padding
//!   fields (`_padN`) and generates a `const fn new(..)`.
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
//! A wrong layout without `auto_pad` is a compile error:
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
//! `glam::Mat3` (36 B) has no WGSL equivalent (`mat3x3<f32>` is 48 B):
//!
//! ```compile_fail
//! use bevy::math::Mat3;
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Xform { basis: Mat3 }
//! ```
//!
//! `[Vec3; N]` has stride 12 in Rust and 16 in WGSL:
//!
//! ```compile_fail
//! use bevy::math::Vec3;
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Pts { p: [Vec3; 4] }
//! ```
//!
//! In a `uniform`, arrays need a stride that is a multiple of 16:
//!
//! ```compile_fail
//! #[prism_gpu::gpu_type(auto_pad, uniform)]
//! #[derive(Clone, Copy)]
//! struct Cfg { a: f32, weights: [f32; 4] }
//! ```
//!
//! Types without a WGSL layout (`f64`, `bool`, ...) are rejected too:
//!
//! ```compile_fail
//! #[derive(prism_gpu::GpuType, Clone, Copy)]
//! #[repr(C)]
//! struct S { x: f64 }
//! ```
//!
//! Field names that are WGSL/WESL reserved words (`active`, `patch`, `filter`, `loop`, ...)
//! are a compile error, with a suggestion to rename (e.g. `active_` or `is_active`); without
//! this the shader would only break at runtime. The same applies to the fields of
//! `#[derive(Kernel)]`, `#[derive(MaterialGlobals)]` and `#[derive(SurfaceMaterial)]`:
//!
//! ```compile_fail
//! #[prism_gpu::gpu_type(auto_pad)]
//! #[derive(Clone, Copy)]
//! struct Cell { active: u32, density: f32 }
//! // error: the field `active` goes to the shader, but it is a WGSL/WESL reserved word;
//! //        rename it (e.g. `active_` or `is_active`)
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
//! The derive also generates `encase::ShaderType`/`ShaderSize`/`WriteInto`/`ReadFrom`/`CreateFrom`
//! via byte copy, so a `GpuType` can be used in an `AsBindGroup`'s `#[uniform]`.

#![warn(missing_docs)]

extern crate self as prism_gpu;

mod buffer;
pub mod capabilities;
pub mod editor;
pub mod globals;
pub mod layout;
mod readback;
pub mod recovery;
mod register;
mod types;

pub use buffer::{
    BufferElement, GpuAssets, GpuBuffer, GpuBufferDesc, GpuTexture, buffer_alive, buffer_element,
};
pub use capabilities::{ComputeDisabled, ComputeFallback, GpuCapabilities};
pub use editor::{EditorAssets, EditorOwned};
pub use globals::{GlobalsBuffer, MaterialGlobals, MaterialGlobalsAppExt};
pub use prism_macros::{GpuType, gpu_type};
pub use readback::{
    BatchMirror, BatchRead, CpuMirror, GpuBytesMirror, GpuRead, GpuReadbackCommandsExt,
    READBACK_RING_SLOTS, ReadbackBackend, ReadbackBuilder, ReadbackError, ReadbackLatency,
};
pub use recovery::{
    GpuDeviceGeneration, GpuErrorLog, GpuErrorQuarantine, GpuErrorRecord, GpuRecoverySettings,
    GpuRecoveryState, GpuStateLost, RecentDispatches,
};
pub use register::{GpuTypeAppExt, GpuTypeModules};
pub use types::{GpuEnum, GpuLayout, GpuMember, GpuStruct, GpuType};

/// Texture format (from wgpu), for [`GpuAssets::storage_texture_2d`]/`_3d`, and the extent and dimension
/// to build an `Image` with.
pub use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};

use bevy::prelude::*;

/// Everything needed to use `prism_gpu`.
pub mod prelude {
    pub use crate::{
        ComputeFallback, CpuMirror, EditorAssets, EditorOwned, GpuAssets, GpuBuffer, GpuBufferDesc,
        GpuCapabilities, GpuEnum, GpuLayout, GpuRead, GpuReadbackCommandsExt, GpuStateLost,
        GpuTexture, GpuType, GpuTypeAppExt, MaterialGlobals, MaterialGlobalsAppExt, PrismGpuPlugin,
        TextureFormat, gpu_type,
    };
}

#[doc(hidden)]
pub mod __private {
    pub use bytemuck;
    pub use encase;
    pub use prism_shader as shader;
}

/// Plugin for Prism's GPU resources.
///
/// - [`GpuTypeModules`] (WESL modules of the `GpuType`s);
/// - readback ([`ReadbackBackend`], [`ReadbackLatency`]; Prism's own recovery-tolerant path);
/// - [`recovery`]: `RenderErrorHandler` wrapper, [`GpuStateLost`], per-frame `poll`;
/// - [`capabilities`]: [`GpuCapabilities`] and the [`ComputeFallback`] policy.
pub struct PrismGpuPlugin;

impl Plugin for PrismGpuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GpuTypeModules>()
            .init_resource::<ReadbackLatency>()
            .init_resource::<EditorAssets>()
            .register_type::<EditorOwned>();
        readback::build(app);
        recovery::build(app);
        capabilities::build(app);
    }

    fn finish(&self, app: &mut App) {
        // Initial estimate; Prism's path replaces it with the measured age.
        let bevy_backend = app
            .world()
            .get_resource::<ReadbackBackend>()
            .is_some_and(|b| *b == ReadbackBackend::Bevy);
        // Measured (prism_test's tests/readback_latency.rs): Bevy's path delivers 3 frames old
        // with and without pipelined rendering; Prism's, 2 (3 if the GPU lags).
        let estimate = if bevy_backend { 3 } else { 2 };
        app.insert_resource(ReadbackLatency(estimate));
        recovery::finish(app);
        capabilities::finish(app);
    }
}
