//! Compute de primeira classe sobre o Bevy 0.20 (proposta §7, `docs/phase-1-design.md` §5).
//!
//! - **Definição** (decisão D2): um struct com `#[derive(Kernel)]` diz o shader, o entry point e
//!   os bindings (por anotação). O Prism gera o módulo `prism_generated::<nome>` com as `var`s
//!   (decisão D4), deriva o layout do bind group, valida Rust↔shader com a reflection e
//!   especializa um pipeline por variante (`#[variant]`).
//! - **Execução**: um componente — o kernel + [`Dispatch`] + [`RunEvery`]/[`RunOnce`]
//!   (+ [`GpuStage`], [`Paused`], [`PipelinePolicy`], [`JobOrder`]). O estado sai em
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
//! # Como funciona num frame
//!
//! 1. `PostUpdate` ([`PrismComputeSystems::Plan`]): para cada variante usada, a reflection do
//!    `ShaderWatch` é validada contra os bindings Rust; erro → `ShaderError` (estilo rustc) +
//!    [`JobStatus::Error`], e o job não é extraído (nunca chega ao wgpu com layout errado). O
//!    `@workgroup_size` é resolvido (inclusive via constantes `override`).
//! 2. `ExtractSchedule`: os jobs válidos e não pausados vão para o render world.
//! 3. `Render`/`PrepareBindGroups`: pipeline por (variante, constantes) via
//!    `PipelineCache::queue_compute_pipeline`, bind group em cache (só refeito quando os
//!    recursos mudam), número de workgroups (`per_element`/`per_pixel` seguem o tamanho atual).
//! 4. `RenderGraph`/`Core3d`/`Core2d`: um executor por [`GpuStage`] com arestas fortes; dentro do
//!    estágio, um compute pass com os dispatches em ordem ([`JobOrder`], depois ordem de spawn).
//! 5. `PreUpdate` do frame seguinte: [`JobStatus`] e `RunOnce` consumidos voltam ao main world.

#![warn(missing_docs)]
// Como no `prism_shader`: `ShaderDiagnostic` é o tipo de erro do contrato; caminhos frios.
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

/// API de uso do `prism_compute`.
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

/// Caminhos usados pelo código gerado por `#[derive(Kernel)]`. Não é API pública.
#[doc(hidden)]
pub mod __private {
    pub use bevy;
    pub use bevy::shader::ShaderRef;
    pub use prism_gpu as gpu;
    pub use prism_shader as shader;

    /// `app.register_gpu_type::<T>()` se houver `Assets<Shader>`.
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
