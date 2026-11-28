//! [`GpuMesh`]: geometry generated on the GPU by kernels and drawn as a regular `Mesh3d`
//! (prism-qzi.26, `docs/phase-3-design.md` §3.8).
//!
//! A kernel writes vertices ([`GpuMeshVertex`]) and indices (`u32`, mesh-relative) into regular
//! `GpuBuffer`s; Prism copies (GPU → GPU, no round trip through the CPU) those buffers to the
//! mesh's position in the slabs of Bevy's mesh allocator, every frame, in a graph render system
//! (`prism_instances::gpu_mesh`, stage `FrameStart`, after the kernels that write the buffers).
//! The entity is a regular `Mesh3d`: any material (`StandardMaterial` or surface material),
//! prepass, deferred and shadows.
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use prism_compute::prelude::*;
//! # use prism_gpu::prelude::*;
//! # use prism_instances::prelude::*;
//! fn setup(mut commands: Commands, mut gpu: GpuAssets, mut meshes: ResMut<Assets<Mesh>>,
//!          mut mats: ResMut<Assets<StandardMaterial>>) {
//!     let vertices = gpu.buffer_uninit::<GpuMeshVertex>(65 * 65);
//!     let indices = gpu.buffer_uninit::<u32>(64 * 64 * 6);
//!     // .. a kernel writes `vertices`/`indices` (see the WESL below) ..
//!     let terrain = GpuMesh::new(&mut meshes, &vertices, &indices, 65 * 65, 64 * 64 * 6);
//!     commands.spawn((terrain.bundle(), MeshMaterial3d(mats.add(Color::WHITE))));
//! }
//! ```
//!
//! ```wesl
//! import bevy_prism::mesh::GpuMeshVertex;
//! // vertices[i] = GpuMeshVertex(array(p.x, p.y, p.z), array(n.x, n.y, n.z), array(uv.x, uv.y));
//! // indices[k] = i;   // mesh-relative (Bevy adds base_vertex at draw time)
//! ```
//!
//! # Layout and limits
//!
//! - Vertex: position, normal and UV 0 (`Float32x3`, `Float32x3`, `Float32x2`, 32 bytes, in
//!   this order: the order of Bevy's interleaved buffer). No tangents, no compression. `u32`
//!   indices, `TriangleList`.
//! - **Fixed count:** `vertex_count`/`index_count` are the mesh capacity; the unused tail must
//!   hold degenerate triangles (equal indices). Indirect count only through the
//!   [`GpuInstances`](crate::GpuInstances) path.
//! - **Culling:** the mesh AABB is unknown on the CPU: [`GpuMesh`] puts `NoFrustumCulling` on
//!   the entity, or the `Aabb` given in [`with_bounds`](GpuMesh::with_bounds).
//! - **Mesh allocator:** the mesh is `RenderAssetUsages::RENDER_WORLD` (the CPU data is just
//!   placeholder zeros). When a slab grows, Bevy 0.20.1 copies the old contents on the GPU
//!   (`SlabAllocator::reallocate_slab`), and Prism's copy runs **every frame** from the kernel's
//!   buffers, resolving the current position in the allocator: the geometry is never lost or
//!   stale after a reallocation (verified in `tests/gpu_mesh.rs`). Cost: a copy of
//!   `32 × vertex_count + 4 × index_count` bytes per frame. Do not modify the `Mesh` asset on
//!   the CPU (Bevy would re-upload it with the placeholder zeros until the next copy).

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use prism_bevy_compat::mesh_render::MeshAllocator;
use prism_bevy_compat::render::{Extract, RenderContext, ShaderBuffer};
use prism_compute::{GpuStage, PrismResources};
use prism_gpu::{GpuBuffer, GpuType};
use prism_graph::{Access, GpuResource};

/// Name (and graph label) of the render system that copies the [`GpuMesh`]es to the allocator.
pub const GPU_MESH_COPY_LABEL: &str = "prism_instances::gpu_mesh";

/// A [`GpuMesh`] vertex (WESL module `bevy_prism::mesh`): 32 bytes, Bevy's interleaved layout
/// for position + normal + UV 0.
#[derive(GpuType, Clone, Copy, Debug, Default, PartialEq)]
#[gpu(module = "bevy_prism::mesh")]
#[repr(C)]
pub struct GpuMeshVertex {
    /// Position (local space).
    pub position: [f32; 3],
    /// Normal (local space, normalized).
    pub normal: [f32; 3],
    /// UV 0.
    pub uv: [f32; 2],
}

impl GpuMeshVertex {
    /// Vertex with `position`, `normal` and `uv`.
    pub fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
        }
    }
}

/// Bytes per vertex ([`GpuMeshVertex`]).
pub const GPU_MESH_VERTEX_SIZE: u64 = 32;

/// Mesh whose vertices and indices are written by kernels (see the [module](self)).
///
/// When inserted on an entity, adds `NoFrustumCulling` (or the `Aabb` from
/// [`with_bounds`](Self::with_bounds) + `NoAutoAabb`).
#[derive(Component, Clone, Debug, PartialEq)]
#[component(on_insert = gpu_mesh_culling)]
pub struct GpuMesh {
    mesh: Handle<Mesh>,
    vertices: Handle<ShaderBuffer>,
    indices: Handle<ShaderBuffer>,
    vertex_count: u32,
    index_count: u32,
    bounds: Option<Aabb>,
}

impl GpuMesh {
    /// Creates the placeholder mesh (`vertex_count` vertices, `index_count` `u32` indices) in
    /// `meshes` and binds it to the buffers written by the kernels. The buffers must have at
    /// least those capacities.
    ///
    /// # Panics
    ///
    /// If `index_count` is not a multiple of 3.
    pub fn new(
        meshes: &mut Assets<Mesh>,
        vertices: &GpuBuffer<GpuMeshVertex>,
        indices: &GpuBuffer<u32>,
        vertex_count: u32,
        index_count: u32,
    ) -> Self {
        assert!(
            index_count.is_multiple_of(3),
            "GpuMesh: index_count ({index_count}) must be a multiple of 3 (TriangleList)"
        );
        let n = vertex_count as usize;
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0f32; 3]; n])
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0f32; 3]; n])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0f32; 2]; n])
        .with_inserted_indices(Indices::U32(vec![0; index_count as usize]));
        Self {
            mesh: meshes.add(mesh),
            vertices: vertices.handle().clone(),
            indices: indices.handle().clone(),
            vertex_count,
            index_count,
            bounds: None,
        }
    }

    /// Box (local space) that contains all the generated geometry: enables frustum culling.
    pub fn with_bounds(mut self, min: Vec3, max: Vec3) -> Self {
        self.bounds = Some(Aabb::from_min_max(min, max));
        self
    }

    /// The placeholder mesh (for `Mesh3d`).
    pub fn mesh(&self) -> Handle<Mesh> {
        self.mesh.clone()
    }

    /// Vertex capacity.
    pub fn vertex_count(&self) -> u32 {
        self.vertex_count
    }

    /// Index capacity.
    pub fn index_count(&self) -> u32 {
        self.index_count
    }

    /// `(Mesh3d, GpuMesh)`.
    pub fn bundle(self) -> (Mesh3d, GpuMesh) {
        (Mesh3d(self.mesh.clone()), self)
    }
}

fn gpu_mesh_culling(mut world: DeferredWorld, ctx: HookContext) {
    let Some(bounds) = world.get::<GpuMesh>(ctx.entity).map(|m| m.bounds) else {
        return;
    };
    let mut commands = world.commands();
    let mut e = commands.entity(ctx.entity);
    match bounds {
        Some(aabb) => {
            e.try_insert((aabb, NoAutoAabb));
        }
        None => {
            e.try_insert(NoFrustumCulling);
        }
    }
}

/// The copy system reads all the [`GpuMesh`] buffers (for the graph) and only runs if there is
/// any.
pub(crate) fn sync_mesh_copy(
    q: Query<&GpuMesh>,
    registry: Option<ResMut<prism_compute::RenderSystemRegistry>>,
) {
    let Some(mut registry) = registry else { return };
    let mut reads: Vec<(GpuResource, Access)> = Vec::new();
    for m in &q {
        for id in [m.vertices.id(), m.indices.id()] {
            let r = (GpuResource::Buffer(id), Access::Read);
            if !reads.contains(&r) {
                reads.push(r);
            }
        }
    }
    let Some(desc) = registry.get_mut(GPU_MESH_COPY_LABEL) else {
        return;
    };
    let enabled = !reads.is_empty();
    if desc.accesses != reads || desc.enabled != enabled {
        desc.accesses = reads;
        desc.enabled = enabled;
    }
}

pub(crate) fn mesh_copy_system() -> prism_compute::PrismRenderSystem {
    use prism_compute::IntoPrismRenderSystem;
    copy_gpu_meshes
        .gpu_label(GPU_MESH_COPY_LABEL)
        .gpu_stage(GpuStage::FrameStart)
}

#[derive(Clone)]
pub(crate) struct ExtractedGpuMesh {
    mesh: AssetId<Mesh>,
    vertices: AssetId<ShaderBuffer>,
    indices: AssetId<ShaderBuffer>,
    vertex_count: u32,
    index_count: u32,
}

/// The frame's [`GpuMesh`]es (render world).
#[derive(Resource, Default)]
pub(crate) struct ExtractedGpuMeshes(Vec<ExtractedGpuMesh>);

pub(crate) fn extract_gpu_meshes(mut out: ResMut<ExtractedGpuMeshes>, q: Extract<Query<&GpuMesh>>) {
    out.0.clear();
    for m in &q {
        let item = ExtractedGpuMesh {
            mesh: m.mesh.id(),
            vertices: m.vertices.id(),
            indices: m.indices.id(),
            vertex_count: m.vertex_count,
            index_count: m.index_count,
        };
        // The same mesh on several entities: copy it once.
        if !out.0.iter().any(|e| e.mesh == item.mesh) {
            out.0.push(item);
        }
    }
}

/// Prism render system (`prism_instances::gpu_mesh`, `FrameStart`): copies the buffers of each
/// [`GpuMesh`] to the mesh's **current** position in the mesh allocator's slabs.
fn copy_gpu_meshes(
    mut ctx: RenderContext,
    res: PrismResources,
    allocator: Res<MeshAllocator>,
    meshes: Option<Res<ExtractedGpuMeshes>>,
) {
    let Some(meshes) = meshes else { return };
    for m in &meshes.0 {
        let (Some(src_v), Some(src_i), Some(dst_v), Some(dst_i)) = (
            res.buffer_by_id(m.vertices),
            res.buffer_by_id(m.indices),
            allocator.mesh_vertex_slice(&m.mesh),
            allocator.mesh_index_slice(&m.mesh),
        ) else {
            continue;
        };
        let v_bytes = u64::from(m.vertex_count) * GPU_MESH_VERTEX_SIZE;
        let i_bytes = u64::from(m.index_count) * 4;
        if src_v.size() < v_bytes || src_i.size() < i_bytes {
            continue;
        }
        let encoder = ctx.command_encoder();
        encoder.copy_buffer_to_buffer(
            src_v,
            0,
            dst_v.buffer,
            u64::from(dst_v.range.start) * GPU_MESH_VERTEX_SIZE,
            Some(v_bytes),
        );
        encoder.copy_buffer_to_buffer(
            src_i,
            0,
            dst_i.buffer,
            u64::from(dst_i.range.start) * 4,
            Some(i_bytes),
        );
    }
}
