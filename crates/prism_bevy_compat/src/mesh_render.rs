//! Bevy mesh-rendering types used by Prism's instanced drawing (`prism_instances`, Phase 2
//! wave 2): render phases, draw commands, mesh allocator, per-mesh specialized pipelines and
//! entity sync with the render world.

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

/// Where `mesh` lives in the `render_world` mesh allocator: the id of the vertex slab's buffer
/// and the first vertex. Changes when the slab is reallocated (grows) or the mesh moves to
/// another slab (used by the `GpuMesh` tests, R9).
pub fn mesh_vertex_location(
    render_world: &bevy::prelude::World,
    mesh: bevy::asset::AssetId<bevy::mesh::Mesh>,
) -> Option<(bevy::render::render_resource::BufferId, u32)> {
    let slice = render_world
        .get_resource::<MeshAllocator>()?
        .mesh_vertex_slice(&mesh)?;
    Some((slice.buffer.id(), slice.range.start))
}

// v0.3.2 (prism-aov.22): binned depth phases for the instanced path.
pub use bevy::core_pipeline::deferred::{AlphaMask3dDeferred, Opaque3dDeferred};
pub use bevy::core_pipeline::prepass::{
    AlphaMask3dPrepass, DeferredPrepass, Opaque3dPrepass, OpaqueNoLightmap3dBatchSetKey,
    OpaqueNoLightmap3dBinKey,
};
pub use bevy::pbr::{
    SetPrepassViewBindGroup, SetPrepassViewEmptyBindGroup, Shadow, ShadowBatchSetKey, ShadowBinKey,
};
pub use bevy::render::mesh::allocator::MeshSlabs;
pub use bevy::render::render_phase::{
    BinnedRenderPhaseType, InputUniformIndex, ViewBinnedRenderPhases,
};
pub use bevy::render::view::RetainedViewEntity;
