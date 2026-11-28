//! [`GpuMesh`]: geometria gerada na GPU por kernels e desenhada como uma `Mesh3d` comum
//! (prism-qzi.26, `docs/phase-3-design.md` §3.8).
//!
//! Um kernel escreve vértices ([`GpuMeshVertex`]) e índices (`u32`, relativos à mesh) em
//! `GpuBuffer`s comuns; o Prism copia (GPU → GPU, sem ida e volta pela CPU) esses buffers para a
//! posição da mesh nos slabs do mesh allocator do Bevy, todo frame, num sistema de render do
//! grafo (`prism_instances::gpu_mesh`, estágio `FrameStart`, depois dos kernels que escrevem os
//! buffers). A entidade é uma `Mesh3d` comum: qualquer material (`StandardMaterial` ou surface
//! material), prepass, deferred e sombras.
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
//!     // .. um kernel escreve `vertices`/`indices` (ver o WESL abaixo) ..
//!     let terrain = GpuMesh::new(&mut meshes, &vertices, &indices, 65 * 65, 64 * 64 * 6);
//!     commands.spawn((terrain.bundle(), MeshMaterial3d(mats.add(Color::WHITE))));
//! }
//! ```
//!
//! ```wesl
//! import bevy_prism::mesh::GpuMeshVertex;
//! // vertices[i] = GpuMeshVertex(array(p.x, p.y, p.z), array(n.x, n.y, n.z), array(uv.x, uv.y));
//! // indices[k] = i;   // relativo à mesh (o Bevy soma o base_vertex no desenho)
//! ```
//!
//! # Layout e limites
//!
//! - Vértice: posição, normal e UV 0 (`Float32x3`, `Float32x3`, `Float32x2`, 32 bytes, nesta
//!   ordem: a ordem do buffer intercalado do Bevy). Sem tangentes, sem compressão. Índices
//!   `u32`, `TriangleList`.
//! - **Contagem fixa:** `vertex_count`/`index_count` são a capacidade da mesh; a cauda não usada
//!   deve ter triângulos degenerados (índices iguais). Contagem indireta só pelo caminho
//!   [`GpuInstances`](crate::GpuInstances).
//! - **Culling:** o AABB da mesh é desconhecido na CPU: o [`GpuMesh`] põe `NoFrustumCulling`
//!   na entidade, ou o `Aabb` dado em [`with_bounds`](GpuMesh::with_bounds).
//! - **Mesh allocator:** a mesh é `RenderAssetUsages::RENDER_WORLD` (os dados de CPU são só
//!   zeros de reserva). Quando um slab cresce, o Bevy 0.20.1 copia o conteúdo antigo na GPU
//!   (`SlabAllocator::reallocate_slab`), e a cópia do Prism roda **todo frame** a partir dos
//!   buffers do kernel, resolvendo a posição atual no alocador: a geometria nunca fica perdida
//!   nem desatualizada por realocação (verificado em `tests/gpu_mesh.rs`). Custo: uma cópia de
//!   `32 × vertex_count + 4 × index_count` bytes por frame. Não modifique o asset `Mesh` na CPU
//!   (o Bevy o reenviaria com os zeros de reserva até a cópia seguinte).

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

/// Nome (e rótulo no grafo) do sistema de render que copia os [`GpuMesh`] para o alocador.
pub const GPU_MESH_COPY_LABEL: &str = "prism_instances::gpu_mesh";

/// Um vértice de [`GpuMesh`] (módulo WESL `bevy_prism::mesh`): 32 bytes, o layout intercalado
/// do Bevy para posição + normal + UV 0.
#[derive(GpuType, Clone, Copy, Debug, Default, PartialEq)]
#[gpu(module = "bevy_prism::mesh")]
#[repr(C)]
pub struct GpuMeshVertex {
    /// Posição (espaço local).
    pub position: [f32; 3],
    /// Normal (espaço local, normalizada).
    pub normal: [f32; 3],
    /// UV 0.
    pub uv: [f32; 2],
}

impl GpuMeshVertex {
    /// Vértice com `position`, `normal` e `uv`.
    pub fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
        }
    }
}

/// Bytes por vértice ([`GpuMeshVertex`]).
pub const GPU_MESH_VERTEX_SIZE: u64 = 32;

/// Mesh cujos vértices e índices são escritos por kernels (ver o [módulo](self)).
///
/// Ao entrar numa entidade, põe `NoFrustumCulling` (ou o `Aabb` de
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
    /// Cria a mesh de reserva (`vertex_count` vértices, `index_count` índices `u32`) em
    /// `meshes` e liga-a aos buffers escritos pelos kernels. Os buffers precisam ter pelo menos
    /// essas capacidades.
    ///
    /// # Panics
    ///
    /// Se `index_count` não for múltiplo de 3.
    pub fn new(
        meshes: &mut Assets<Mesh>,
        vertices: &GpuBuffer<GpuMeshVertex>,
        indices: &GpuBuffer<u32>,
        vertex_count: u32,
        index_count: u32,
    ) -> Self {
        assert!(
            index_count.is_multiple_of(3),
            "GpuMesh: index_count ({index_count}) tem de ser múltiplo de 3 (TriangleList)"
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

    /// Caixa (espaço local) que contém toda a geometria gerada: liga o frustum culling.
    pub fn with_bounds(mut self, min: Vec3, max: Vec3) -> Self {
        self.bounds = Some(Aabb::from_min_max(min, max));
        self
    }

    /// A mesh de reserva (para `Mesh3d`).
    pub fn mesh(&self) -> Handle<Mesh> {
        self.mesh.clone()
    }

    /// Capacidade de vértices.
    pub fn vertex_count(&self) -> u32 {
        self.vertex_count
    }

    /// Capacidade de índices.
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

/// O sistema de cópia lê todos os buffers dos [`GpuMesh`] (para o grafo) e só roda se houver
/// algum.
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

/// Os [`GpuMesh`] do frame (render world).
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
        // A mesma mesh em várias entidades: copia uma vez.
        if !out.0.iter().any(|e| e.mesh == item.mesh) {
            out.0.push(item);
        }
    }
}

/// Sistema de render do Prism (`prism_instances::gpu_mesh`, `FrameStart`): copia os buffers de
/// cada [`GpuMesh`] para a posição **atual** da mesh nos slabs do mesh allocator.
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
