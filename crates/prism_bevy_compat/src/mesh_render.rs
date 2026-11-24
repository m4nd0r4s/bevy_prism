//! Tipos do render de meshes do Bevy usados pelo desenho instanciado do Prism
//! (`prism_instances`, Fase 2 leva 2): fases de render, comandos de desenho, mesh allocator,
//! pipelines especializados por mesh e sincronização de entidades com o render world.

pub use bevy::core_pipeline::core_3d::{
    CORE_3D_DEPTH_FORMAT, Transparent3d, TransparentSortingInfo3d,
};
pub use bevy::mesh::{MeshVertexBufferLayoutRef, VertexAttributeDescriptor};
pub use bevy::render::batching::NoAutomaticBatching;
pub use bevy::render::mesh::allocator::MeshAllocator;
pub use bevy::render::mesh::{RenderMesh, RenderMeshBufferInfo};
pub use bevy::render::render_phase::{
    AddRenderCommand, DrawFunctions, PhaseItem, PhaseItemExtraIndex, RenderCommand,
    RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases,
};
pub use bevy::render::render_resource::{
    SpecializedMeshPipeline, SpecializedMeshPipelineError, SpecializedMeshPipelines,
};
pub use bevy::render::sync_world::{MainEntity, RenderEntity, SyncToRenderWorld};
pub use bevy::render::view::ExtractedView;
