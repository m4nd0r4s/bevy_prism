//! First-class compute on Bevy 0.20 (proposal §7, `docs/phase-1-design.md` §5).
//!
//! - **Definition** (decision D2): a struct with `#[derive(Kernel)]` states the shader, the entry
//!   point and the bindings (by annotation). Prism generates the module `prism_generated::<name>`
//!   with the `var`s (decision D4), derives the bind group layout, validates Rust↔shader with
//!   reflection and specializes one pipeline per variant (`#[variant]`).
//! - **Execution**: a component — the kernel + [`Dispatch`] + [`RunEvery`]/[`RunOnce`]
//!   (+ [`GpuStage`], [`Paused`], [`PipelinePolicy`], [`JobOrder`]). The state comes out in
//!   [`JobStatus`].
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_compute::prelude::*;
//! use prism_gpu::prelude::*;
//!
//! #[derive(Kernel, Clone)]
//! #[kernel(shader = "shaders/double.wesl", entry = "main", constants(WG = 64))]
//! struct Double {
//!     #[storage(read)] input: GpuBuffer<f32>,
//!     #[storage(write)] output: GpuBuffer<f32>,
//! }
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets) {
//!     let input = gpu.buffer(vec![1.0f32; 1024]);
//!     let output = gpu.buffer_uninit::<f32>(1024);
//!     commands.spawn((Double { input: input.clone(), output }, Dispatch::per_element(&input)));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismComputePlugin))
//!     .add_kernel::<Double>()
//!     .add_systems(Startup, setup)
//!     .run();
//! ```
//!
//! ```wesl
//! // assets/shaders/double.wesl
//! import prism_generated::double::{input, output};
//! override WG: u32 = 64;
//! @compute @workgroup_size(WG)
//! fn main(@builtin(global_invocation_id) id: vec3<u32>) {
//!     if id.x < arrayLength(&input) { output[id.x] = input[id.x] * 2.0; }
//! }
//! ```
//!
//! # How it works in a frame
//!
//! 1. `PostUpdate` ([`PrismComputeSystems::Plan`]): for each variant in use, the `ShaderWatch`
//!    reflection is validated against the Rust bindings; error → `ShaderError` (rustc style) +
//!    [`JobStatus::Error`], and the job is not extracted (it never reaches wgpu with a wrong
//!    layout). The `@workgroup_size` is resolved (including via `override` constants).
//! 2. `ExtractSchedule`: valid, unpaused jobs go to the render world.
//! 3. `Render`/`PrepareBindGroups`: a pipeline per (variant, constants) via
//!    `PipelineCache::queue_compute_pipeline`, a cached bind group (only rebuilt when the
//!    resources change), the workgroup count (`per_element`/`per_pixel` follow the current size).
//! 4. `RenderGraph`/`Core3d`/`Core2d`: one executor per [`GpuStage`] with strong edges; within the
//!    stage, one compute pass with the dispatches in order ([`JobOrder`], then spawn order).
//! 5. `PreUpdate` of the next frame: [`JobStatus`] and consumed `RunOnce` return to the main world.

#![warn(missing_docs)]
// As in `prism_shader`: `ShaderDiagnostic` is the contract error type; cold paths.
#![allow(clippy::result_large_err)]

pub mod activity;
mod commands;
mod debug;
mod double;
mod dynamic;
mod graph;
mod indirect;
mod job;
mod kernel;
mod names;
mod plugin;
mod recovery;
mod registry;
mod render;
mod render_system;
mod runs;
mod sequence;
mod step;
mod timing;
pub mod views;

pub use commands::{
    DispatchBuilder, GpuAlgorithm, GpuAlgorithmAppExt, GpuCommandQueue, GpuCommands,
    MAX_COMMAND_DEFER_FRAMES, RecordedRange,
};
pub use double::{
    DoubleAssetsExt, DoubleBuffer, DoubleTexture, PingPongSide, SwapState, Swappable,
};
pub use dynamic::{
    ComputeJob, ComputeJobCache, JobResource, JobValue, KernelAsset, KernelAssetPaths,
    KernelAssets, ResolvedJob, compute_job_pipeline_cores, compute_job_shader_copies,
    load_kernel_asset, resolve_compute_job,
};
pub use sequence::ComputeSequence;
pub use step::{ComputeStep, IntoComputeStep};

pub use graph::JobSchedule;
pub use indirect::{
    DispatchIndirectArgs, DrawIndexedIndirectArgs, DrawIndirectArgs, IndirectAssetsExt,
};
pub use job::{
    AsImageHandle, Dispatch, GpuStage, JobOrder, JobSeq, JobStatus, Paused, PipelinePolicy,
    RunEvery, RunManual, RunOnChange, RunOnce, fold_workgroups, workgroup_count,
};
pub use kernel::{
    Access, KERNEL_BIND_GROUP, Kernel, KernelBinding, KernelBindingKind, KernelImage,
    KernelResource, VIEW_BIND_GROUP, ValidatedVariant, ViewBinding, ViewResource,
    bind_group_layout, check_stage_limit, check_stage_limits, check_storage_buffer_limit,
    generate_module_source, kernel_accesses, parse_storage_format, storage_format_name,
    validate_kernel, view_bind_group_layout,
};
pub use names::{GpuResourceNames, NamedGpuResource};
pub use plugin::{KernelAppExt, PrismComputePlugin, PrismComputeSystems};
pub use prism_graph::{
    AmbiguityPolicy, GpuConsumer, GpuLabel, GpuOrder, GpuResource, GraphDiagnostic, GraphSettings,
    PrismGraph, Scope,
};
pub use prism_macros::Kernel;
pub use recovery::{Quarantined, RerunOnRecovery, init_kernel_render_resources};
pub use render::NoPrismViewJobs;
pub use render::PrismRenderSystems;
pub use render_system::{
    IntoPrismRenderSystem, PrismRenderSystem, PrismRenderSystemAppExt, PrismResources,
    RenderSystemDesc, RenderSystemRegistry,
};
pub use timing::{NodeTiming, PrismTimingSettings, PrismTimings};
pub use views::{PrismViewSlots, RunInShadowViews, ViewKind, ViewSlot};

/// The `prism_compute` user API.
pub mod prelude {
    pub use crate::{
        ComputeJob, ComputeSequence, Dispatch, DispatchIndirectArgs, DoubleAssetsExt, DoubleBuffer,
        DoubleTexture, DrawIndirectArgs, GpuAlgorithm, GpuAlgorithmAppExt, GpuCommands,
        GpuConsumer, GpuLabel, GpuOrder, GpuStage, IndirectAssetsExt, IntoPrismRenderSystem,
        JobOrder, JobStatus, Kernel, KernelAppExt, KernelAsset, KernelAssets, NoPrismViewJobs,
        Paused, PipelinePolicy, PrismComputePlugin, PrismGraph, PrismRenderSystemAppExt,
        PrismResources, PrismTimingSettings, PrismTimings, RerunOnRecovery, RunEvery,
        RunInShadowViews, RunManual, RunOnChange, RunOnce, ViewBinding,
    };
}

/// Paths used by code generated by `#[derive(Kernel)]`. Not public API.
#[doc(hidden)]
pub mod __private {
    pub use bevy;
    pub use bevy::shader::ShaderRef;
    pub use prism_gpu as gpu;
    pub use prism_shader as shader;

    /// `app.register_gpu_type::<T>()` if `Assets<Shader>` exists.
    pub fn register_gpu_type<T: prism_gpu::GpuType>(app: &mut bevy::app::App) {
        use prism_gpu::GpuTypeAppExt;
        if app
            .world()
            .contains_resource::<bevy::asset::Assets<bevy::shader::Shader>>()
        {
            app.register_gpu_type::<T>();
        }
    }
}
