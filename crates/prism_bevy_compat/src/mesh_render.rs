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

/// Onde a mesh `mesh` está no mesh allocator do `render_world`: o id do buffer do slab de
/// vértices e o primeiro vértice. Muda quando o slab é realocado (cresce) ou a mesh muda de slab
/// (usado nos testes do `GpuMesh`, R9).
pub fn mesh_vertex_location(
    render_world: &bevy::prelude::World,
    mesh: bevy::asset::AssetId<bevy::mesh::Mesh>,
) -> Option<(bevy::render::render_resource::BufferId, u32)> {
    let slice = render_world
        .get_resource::<MeshAllocator>()?
        .mesh_vertex_slice(&mesh)?;
    Some((slice.buffer.id(), slice.range.start))
}
