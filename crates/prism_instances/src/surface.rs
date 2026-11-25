//! `GpuInstances` desenhadas com um surface material (prism-aov.21, `docs/fase-3-design.md`
//! §3.8): o caminho instanciado próprio do Prism, no main pass.
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use prism_gpu::prelude::*;
//! # use prism_instances::prelude::*;
//! # use prism_material::prelude::*;
//! #[gpu_type(module = "game::grass", auto_pad)]
//! #[derive(Clone, Copy, Default)]
//! struct Blade { position: Vec3, height: f32 }
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/grass.wesl", cull = None, double_sided = true)]
//! struct Grass {
//!     #[param] base: Vec4,
//!     #[storage(read)] blades: GpuBuffer<Blade>, // o MESMO buffer do GpuInstances
//! }
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets, mut grass: ResMut<Assets<Grass>>,
//!          mut meshes: ResMut<Assets<Mesh>>) {
//!     let visible = gpu.buffer_uninit::<Blade>(100_000);
//!     let args = gpu.buffer(vec![0u32; 5]); // um kernel de culling escreve args[1]
//!     let material = grass.add(Grass { base: Vec4::new(0.2, 0.6, 0.1, 1.0), blades: visible.clone() });
//!     commands.spawn((
//!         Mesh3d(meshes.add(Cuboid::new(0.02, 0.5, 0.02))),
//!         GpuInstances::indirect(&visible, &args),
//!         InstancedMaterial::new(material), // não MeshMaterial3d: o Bevy desenharia 1 cópia
//!     ));
//! }
//! // app.add_surface_material::<Grass>() + PrismInstancesPlugin
//! # fn main() {}
//! ```
//!
//! ```wesl
//! // assets/materials/grass.wesl: o mesmo surface()/vertex() de uma mesh comum
//! fn vertex(in: VertexInput) -> VertexOut {
//!     let b = grass::blades[in.instance_index];   // instância do desenho (mesh comum: 0)
//!     var out = default_vertex(in);
//!     out.world_position += b.position;
//!     return out;
//! }
//! ```
//!
//! # Contrato
//!
//! - `VertexInput.instance_index` e `SurfaceInput.instance_index` = índice da instância no
//!   desenho (`0..instance_count`); numa mesh comum, 0. Os dados da instância vêm de um
//!   `#[storage(read)]` do material ligado ao mesmo `GpuBuffer` do [`GpuInstances`].
//! - `world_from_local` é o transform da **entidade** (igual para todas as instâncias): é o
//!   `vertex()` que posiciona cada instância. Sem `vertex()`, todas se sobrepõem.
//! - `tag` = 0 (sem `MeshTag`/`#[instance]` por instância).
//! - Def `PRISM_GPU_INSTANCES` nos dois estágios (contrato §2.3).
//!
//! # Limitações (v0.3)
//!
//! - **Só main pass** (forward). As instâncias **não** entram no depth/normal/motion prepass nem
//!   no deferred, **não projetam sombra** (recebem: `NotShadowReceiver` na entidade desliga) e
//!   não aparecem no SSAO/TAA/motion blur. Prepass e sombras: prism-aov.22.
//! - O desenho entra na fase `Transparent3d` (ordenada pelo centro da entidade), depois dos
//!   opacos, com escrita de profundidade e sem mistura para materiais opacos.
//! - Meshes com morph targets ou skinning não são suportadas (erro no log).
//! - Sem frustum culling do Bevy (`NoFrustumCulling`): culling é trabalho de um kernel.

use bevy::asset::UntypedHandle;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::light::NotShadowReceiver;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::instanced_material::{
    InstanceMeshBindGroups, InstancedMaterialPipelines, MaterialBindGroupParam,
    SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup, material_bind_group,
};
use prism_bevy_compat::mesh_render::{
    DrawFunctions, ExtractedView, MainEntity, MeshAllocator, PhaseItem, PhaseItemExtraIndex,
    RenderCommand, RenderCommandResult, RenderEntity, RenderMesh, SetItemPipeline,
    TrackedRenderPass, Transparent3d, TransparentSortingInfo3d, ViewSortedRenderPhases,
};
use prism_bevy_compat::render::render_resource::IndexFormat;
use prism_bevy_compat::render::{
    BindGroup, Buffer, Extract, RenderAssets, RenderDevice, ShaderBuffer,
};
use prism_material::SurfaceMaterial;
use prism_material::codegen::SurfaceShaders;

use crate::render::{ExtractedCount, draw_args};
use crate::{GpuInstances, InstanceCount};

/// O surface material de um [`GpuInstances`] (no lugar do `MeshMaterial3d`, que faria o Bevy
/// desenhar a entidade uma vez pelo caminho comum). Ver o [módulo](self).
#[derive(Component, Clone, Debug)]
pub struct InstancedMaterial {
    material: UntypedHandle,
    name: &'static str,
    vertex: Handle<Shader>,
    fragment: Handle<Shader>,
}

impl InstancedMaterial {
    /// Desenha as instâncias com `material` (registrado com `add_surface_material::<M>()`).
    pub fn new<M: SurfaceMaterial>(material: Handle<M>) -> Self {
        let shaders = SurfaceShaders::of(M::NAME);
        Self {
            material: material.untyped(),
            name: M::NAME,
            vertex: shaders.instanced_vertex,
            fragment: shaders.instanced_fragment,
        }
    }

    /// O asset do material.
    pub fn material(&self) -> &UntypedHandle {
        &self.material
    }

    /// Nome do material (`SurfaceMaterial::NAME`).
    pub fn name(&self) -> &'static str {
        self.name
    }
}

pub(crate) fn build_render_app(render_app: &mut SubApp) {
    prism_bevy_compat::instanced_material::init_instanced_material(render_app);
    render_app
        .init_resource::<ExtractedSurfaceInstances>()
        .init_resource::<PreparedSurfaceInstances>()
        .add_render_command::<Transparent3d, DrawSurfaceInstances>()
        .add_systems(ExtractSchedule, extract_surface_instances)
        .add_systems(
            Render,
            (
                queue_surface_instances.in_set(RenderSystems::QueueMeshes),
                prepare_surface_instances.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
}

use prism_bevy_compat::mesh_render::AddRenderCommand;
use prism_bevy_compat::schedule::{ExtractSchedule, Render, RenderSystems};

// ---------------------------------------------------------------------------
// Extração
// ---------------------------------------------------------------------------

struct SurfaceItem {
    main: Entity,
    render: Entity,
    mesh: AssetId<Mesh>,
    material: bevy::asset::UntypedAssetId,
    count: ExtractedCount,
    transform: GlobalTransform,
    shadow_receiver: bool,
    vertex: Handle<Shader>,
    fragment: Handle<Shader>,
}

#[derive(Resource, Default)]
struct ExtractedSurfaceInstances(Vec<SurfaceItem>);

type SurfaceQuery<'a> = (
    Entity,
    &'a RenderEntity,
    &'a GpuInstances,
    &'a InstancedMaterial,
    &'a Mesh3d,
    &'a GlobalTransform,
    &'a InheritedVisibility,
    Has<NotShadowReceiver>,
);

fn extract_surface_instances(
    mut out: ResMut<ExtractedSurfaceInstances>,
    q: Extract<Query<SurfaceQuery>>,
) {
    out.0.clear();
    for (main, render, inst, material, mesh, transform, visibility, no_shadows) in &q {
        if !visibility.get() {
            continue;
        }
        let count = match &inst.count {
            InstanceCount::Fixed(n) => ExtractedCount::Fixed(*n),
            InstanceCount::Indirect { args, byte_offset } => {
                ExtractedCount::Indirect(args.id(), *byte_offset)
            }
        };
        out.0.push(SurfaceItem {
            main,
            render: render.id(),
            mesh: mesh.id(),
            material: material.material.id(),
            count,
            transform: *transform,
            shadow_receiver: !no_shadows,
            vertex: material.vertex.clone(),
            fragment: material.fragment.clone(),
        });
    }
}

// ---------------------------------------------------------------------------
// Fila
// ---------------------------------------------------------------------------

fn queue_surface_instances(
    draw_functions: Res<DrawFunctions<Transparent3d>>,
    mut pipelines: InstancedMaterialPipelines,
    meshes: Res<RenderAssets<RenderMesh>>,
    extracted: Res<ExtractedSurfaceInstances>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<&ExtractedView>,
    mut reported: Local<bool>,
) {
    if extracted.0.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawSurfaceInstances>();
    for view in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        for item in &extracted.0 {
            let Some(mesh) = meshes.get(item.mesh) else {
                continue;
            };
            let pipeline =
                match pipelines.specialize(view, item.material, mesh, &item.vertex, &item.fragment)
                {
                    Ok(Some(p)) => p,
                    Ok(None) => continue,
                    Err(e) => {
                        if !*reported {
                            *reported = true;
                            error!("GpuInstances + InstancedMaterial: {e}");
                        }
                        continue;
                    }
                };
            phase.add_transient(Transparent3d {
                sorting_info: TransparentSortingInfo3d::Sorted {
                    mesh_center: item.transform.translation(),
                    depth_bias: pipeline.depth_bias,
                },
                distance: 0.0,
                pipeline: pipeline.id,
                entity: (item.render, MainEntity::from(item.main)),
                draw_function: draw,
                batch_range: 0..1,
                extra_index: PhaseItemExtraIndex::None,
                indexed: mesh.indexed(),
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Preparação
// ---------------------------------------------------------------------------

pub(crate) struct PreparedSurfaceItem {
    mesh: AssetId<Mesh>,
    material: bevy::asset::UntypedAssetId,
    mesh_bind_group: BindGroup,
    pub(crate) args: Buffer,
    indexed: Option<IndexFormat>,
    pub(crate) count_src: Option<(AssetId<ShaderBuffer>, u64)>,
}

/// Recursos de GPU do frame do caminho instanciado com material, por entidade do render world.
#[derive(Resource, Default)]
pub(crate) struct PreparedSurfaceInstances {
    pub(crate) items: HashMap<Entity, PreparedSurfaceItem>,
}

fn prepare_surface_instances(
    device: Res<RenderDevice>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    bind_groups: InstanceMeshBindGroups,
    extracted: Res<ExtractedSurfaceInstances>,
    mut prepared: ResMut<PreparedSurfaceInstances>,
) {
    prepared.items.clear();
    for item in &extracted.0 {
        let Some(mesh) = meshes.get(item.mesh) else {
            continue;
        };
        let Some((args, indexed)) = draw_args(&device, &allocator, item.mesh, mesh, item.count)
        else {
            continue;
        };
        let Some(mesh_bind_group) =
            bind_groups.create(item.mesh, &item.transform, item.shadow_receiver)
        else {
            continue;
        };
        prepared.items.insert(
            item.render,
            PreparedSurfaceItem {
                mesh: item.mesh,
                material: item.material,
                mesh_bind_group,
                args,
                indexed,
                count_src: match item.count {
                    ExtractedCount::Indirect(id, offset) => Some((id, offset)),
                    ExtractedCount::Fixed(_) => None,
                },
            },
        );
    }
}

// ---------------------------------------------------------------------------
// Desenho
// ---------------------------------------------------------------------------

type DrawSurfaceInstances = (
    SetItemPipeline,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    DrawSurfaceInstancesCommand,
);

struct DrawSurfaceInstancesCommand;

impl<P: PhaseItem> RenderCommand<P> for DrawSurfaceInstancesCommand {
    type Param = (
        SRes<PreparedSurfaceInstances>,
        SRes<MeshAllocator>,
        MaterialBindGroupParam,
    );
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        _: (),
        _: Option<()>,
        (prepared, allocator, (materials, allocators)): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let prepared = prepared.into_inner();
        let allocator = allocator.into_inner();
        let Some(p) = prepared.items.get(&item.entity()) else {
            return RenderCommandResult::Skip;
        };
        let Some(material) =
            material_bind_group(materials.into_inner(), allocators.into_inner(), p.material)
        else {
            return RenderCommandResult::Skip;
        };
        let Some(vertices) = allocator.mesh_vertex_slice(&p.mesh) else {
            return RenderCommandResult::Skip;
        };
        pass.set_bind_group(2, &p.mesh_bind_group, &[]);
        pass.set_bind_group(3, material, &[]);
        pass.set_vertex_buffer(0, vertices.buffer.slice(..));
        match p.indexed {
            Some(format) => {
                let Some(indices) = allocator.mesh_index_slice(&p.mesh) else {
                    return RenderCommandResult::Skip;
                };
                pass.set_index_buffer(indices.buffer.slice(..), format);
                pass.draw_indexed_indirect(&p.args, 0);
            }
            None => pass.draw_indirect(&p.args, 0),
        }
        RenderCommandResult::Success
    }
}
