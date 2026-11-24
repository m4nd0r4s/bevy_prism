//! Tipos de baixo nível do render do Bevy usados pelo Prism (ver `docs/fase-1-design.md` §1).
//!
//! As outras crates importam daqui em vez de `bevy::render::{render_resource, renderer, ..}`.
//! A regra é verificada por `tests/boundary.rs`.

/// Reexport completo de `bevy::render::render_resource` (pipelines, bind groups, buffers,
/// texturas e os tipos do wgpu).
pub mod render_resource {
    pub use bevy::render::render_resource::*;
}

pub use bevy::render::Extract;
pub use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
pub use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
pub use bevy::render::render_asset::RenderAssets;
pub use bevy::render::render_resource::binding_types;
pub use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    BindGroupLayoutEntry, BindingResource, Buffer, BufferUsages, CachedComputePipelineId,
    CachedPipelineState, ComputePassDescriptor, ComputePipelineDescriptor, Extent3d, PipelineCache,
    ShaderStages, StorageTextureAccess, TextureDimension, TextureFormat, TextureUsages,
};
pub use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
pub use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer, ShaderBufferData};
pub use bevy::render::texture::GpuImage;
pub use bevy::render::view::ViewUniformOffset;
pub use bevy::render::{GpuResourceAppExt, init_gpu_resource};

// Fase 2 (grafo, bindings por view, timings).
pub use bevy::core_pipeline::prepass::ViewPrepassTextures;
pub use bevy::render::renderer::CurrentView;
pub use bevy::render::view::{ViewUniform, ViewUniforms};
/// Tipos do wgpu sem reexport no Bevy (timestamp queries).
pub mod wgpu_extra {
    pub use wgpu::{ComputePassTimestampWrites, QuerySet, QuerySetDescriptor, QueryType};
}
