//! `GpuInstances` desenhadas com um surface material (prism-aov.21, `docs/phase-3-design.md`
//! §3.8): o caminho instanciado próprio do Prism, no main pass, no prepass e nas sombras.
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
//! # Passes (v0.3.2, prism-aov.22)
//!
//! - **Main pass** (forward), na fase `Transparent3d` (ordenada pelo centro da entidade), depois
//!   dos opacos, com escrita de profundidade e sem mistura para materiais opacos. Um material
//!   deferred numa câmera deferred não entra aqui (o G-buffer cuida dele).
//! - **Prepass** (depth, normal, motion) e **G-buffer** (deferred), nas fases binned
//!   `Opaque3dPrepass`/`AlphaMask3dPrepass`/`Opaque3dDeferred`/`AlphaMask3dDeferred`, se o
//!   material tem `prepass` (padrão) e a câmera tem o prepass: SSAO e TAA veem as instâncias.
//! - **Sombras** (cascatas direcionais e faces de luzes pontuais/spot), na fase `Shadow`, se o
//!   material tem `shadows` (padrão) e a entidade não tem `NotShadowCaster`.
//! - A contagem indireta é copiada no `BeforePrepass` (antes das sombras e do prepass) quando o
//!   material entra em algum deles; senão no `AfterPrepass`, como na v0.3.
//! - Culling por view (câmera e sombra): [`GpuInstances::per_view`] + um job `#[view]` com
//!   `#[view(info)]` (e `RunInShadowViews` para as sombras); ver `prism_compute::views`.
//!
//! # Limitações
//!
//! - Motion vectors (v0.4, prism-aov.45): o `previous_world_from_local` é o transform da
//!   entidade no frame anterior (o `PreviousGlobalTransform` do Bevy), então o movimento da
//!   entidade entra, como numa mesh comum; o do `vertex()` também. O movimento de cada instância
//!   que só existe no buffer (um kernel que move as instâncias) não tem "frame anterior": fica de
//!   fora, como num `vertex()` que lê um buffer de compute (R8 da Fase 3).
//! - Meshes com morph targets ou skinning não são suportadas (erro no log).
//! - Sem frustum culling do Bevy (`NoFrustumCulling`): culling é trabalho de um kernel.

use bevy::asset::UntypedHandle;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::instanced_material::{
    DepthPhase, InstanceMeshBindGroups, InstancedMaterialPipelines, InstancedShaders,
    MaterialBindGroupParam, PreviousGlobalTransform, SetMeshViewBindGroup,
    SetMeshViewBindingArrayBindGroup, material_bind_group,
};
use prism_bevy_compat::mesh_render::{
    AlphaMask3dDeferred, AlphaMask3dPrepass, BinnedRenderPhaseType, DeferredPrepass, DrawFunctions,
    ExtractedView, InputUniformIndex, MainEntity, MeshAllocator, MeshSlabs, Opaque3dDeferred,
    Opaque3dPrepass, OpaqueNoLightmap3dBatchSetKey, OpaqueNoLightmap3dBinKey, PhaseItem,
    PhaseItemExtraIndex, RenderCommand, RenderCommandResult, RenderEntity, RenderMesh,
    RetainedViewEntity, SetItemPipeline, SetPrepassViewBindGroup, SetPrepassViewEmptyBindGroup,
    Shadow, ShadowBatchSetKey, ShadowBinKey, TrackedRenderPass, Transparent3d,
    TransparentSortingInfo3d, ViewBinnedRenderPhases, ViewSortedRenderPhases,
};
use prism_bevy_compat::render::{
    BindGroup, Extract, GpuShaderBuffer, LightEntity, RenderAssets, RenderDevice,
};
use prism_compute::PrismViewSlots;
use prism_material::SurfaceMaterial;
use prism_material::codegen::SurfaceShaders;

use crate::GpuInstances;
use crate::render::{ExtractedCount, PreparedArgs, draw_args};

/// O surface material de um [`GpuInstances`] (no lugar do `MeshMaterial3d`, que faria o Bevy
/// desenhar a entidade uma vez pelo caminho comum). Ver o [módulo](self).
#[derive(Component, Clone, Debug)]
pub struct InstancedMaterial {
    material: UntypedHandle,
    name: &'static str,
    shaders: InstancedShaders,
    /// O material entra no prepass ou nas sombras (`#[material(prepass, shadows)]`).
    depth_passes: bool,
}

impl InstancedMaterial {
    /// Desenha as instâncias com `material` (registrado com `add_surface_material::<M>()`).
    pub fn new<M: SurfaceMaterial>(material: Handle<M>) -> Self {
        let shaders = SurfaceShaders::of(M::NAME);
        let info = M::info();
        Self {
            material: material.untyped(),
            name: M::NAME,
            shaders: InstancedShaders {
                vertex: shaders.instanced_vertex,
                fragment: shaders.instanced_fragment,
                prepass: shaders.instanced_prepass,
            },
            depth_passes: info.prepass || info.shadows,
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

    /// O material entra no prepass ou nas sombras: a contagem e o culling têm de estar prontos
    /// no `BeforePrepass`.
    pub fn depth_passes(&self) -> bool {
        self.depth_passes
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
    let world = render_app.world();
    let depth = world.contains_resource::<DrawFunctions<Shadow>>()
        && world.contains_resource::<DrawFunctions<Opaque3dPrepass>>()
        && world.contains_resource::<DrawFunctions<AlphaMask3dPrepass>>()
        && world.contains_resource::<DrawFunctions<Opaque3dDeferred>>()
        && world.contains_resource::<DrawFunctions<AlphaMask3dDeferred>>();
    if depth {
        render_app
            .add_render_command::<Shadow, DrawSurfaceInstancesDepth>()
            .add_render_command::<Opaque3dPrepass, DrawSurfaceInstancesDepth>()
            .add_render_command::<AlphaMask3dPrepass, DrawSurfaceInstancesDepth>()
            .add_render_command::<Opaque3dDeferred, DrawSurfaceInstancesDepth>()
            .add_render_command::<AlphaMask3dDeferred, DrawSurfaceInstancesDepth>()
            .add_systems(
                Render,
                queue_surface_instances_depth.in_set(RenderSystems::QueueMeshes),
            );
    } else {
        warn!("InstancedMaterial: sem o PbrPlugin/prepass do Bevy; só main pass");
    }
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
    instances: AssetId<prism_bevy_compat::render::ShaderBuffer>,
    count: ExtractedCount,
    transform: GlobalTransform,
    /// O transform do frame anterior (motion vectors; prism-aov.45).
    previous: Option<PreviousGlobalTransform>,
    shadow_receiver: bool,
    shadow_caster: bool,
    depth_passes: bool,
    shaders: InstancedShaders,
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
    Option<&'a PreviousGlobalTransform>,
    &'a InheritedVisibility,
    Has<NotShadowReceiver>,
    Has<NotShadowCaster>,
);

fn extract_surface_instances(
    mut out: ResMut<ExtractedSurfaceInstances>,
    q: Extract<Query<SurfaceQuery>>,
) {
    out.0.clear();
    for (
        main,
        render,
        inst,
        material,
        mesh,
        transform,
        previous,
        visibility,
        no_receive,
        no_cast,
    ) in &q
    {
        if !visibility.get() {
            continue;
        }
        out.0.push(SurfaceItem {
            main,
            render: render.id(),
            mesh: mesh.id(),
            material: material.material.id(),
            instances: inst.instances(),
            count: ExtractedCount::of(inst),
            transform: *transform,
            previous: previous.cloned(),
            shadow_receiver: !no_receive,
            shadow_caster: !no_cast,
            depth_passes: material.depth_passes,
            shaders: material.shaders.clone(),
        });
    }
}

// ---------------------------------------------------------------------------
// Fila
// ---------------------------------------------------------------------------

fn report(reported: &mut bool, e: impl std::fmt::Display) {
    if !*reported {
        *reported = true;
        error!("GpuInstances + InstancedMaterial: {e}");
    }
}

fn queue_surface_instances(
    draw_functions: Res<DrawFunctions<Transparent3d>>,
    mut pipelines: InstancedMaterialPipelines,
    meshes: Res<RenderAssets<RenderMesh>>,
    extracted: Res<ExtractedSurfaceInstances>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(&ExtractedView, Has<DeferredPrepass>)>,
    mut reported: Local<bool>,
) {
    if extracted.0.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawSurfaceInstances>();
    for (view, deferred) in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        for item in &extracted.0 {
            let Some(mesh) = meshes.get(item.mesh) else {
                continue;
            };
            if !pipelines.draws_main_pass(item.material, deferred) {
                continue;
            }
            let pipeline = match pipelines.specialize(
                view,
                item.material,
                mesh,
                &item.shaders.vertex,
                &item.shaders.fragment,
            ) {
                Ok(Some(p)) => p,
                Ok(None) => continue,
                Err(e) => {
                    report(&mut reported, e);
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

/// Itens já postos nas fases binned (que são retidas entre frames): tirados e repostos a cada
/// frame.
#[derive(Default)]
struct QueuedDepth(Vec<(DepthPhase, RetainedViewEntity, MainEntity)>);

/// As fases binned de profundidade.
#[derive(bevy::ecs::system::SystemParam)]
struct DepthPhases<'w> {
    shadow: ResMut<'w, ViewBinnedRenderPhases<Shadow>>,
    opaque: ResMut<'w, ViewBinnedRenderPhases<Opaque3dPrepass>>,
    mask: ResMut<'w, ViewBinnedRenderPhases<AlphaMask3dPrepass>>,
    opaque_deferred: ResMut<'w, ViewBinnedRenderPhases<Opaque3dDeferred>>,
    mask_deferred: ResMut<'w, ViewBinnedRenderPhases<AlphaMask3dDeferred>>,
    draw_shadow: Res<'w, DrawFunctions<Shadow>>,
    draw_opaque: Res<'w, DrawFunctions<Opaque3dPrepass>>,
    draw_mask: Res<'w, DrawFunctions<AlphaMask3dPrepass>>,
    draw_opaque_deferred: Res<'w, DrawFunctions<Opaque3dDeferred>>,
    draw_mask_deferred: Res<'w, DrawFunctions<AlphaMask3dDeferred>>,
}

impl DepthPhases<'_> {
    fn remove(&mut self, phase: DepthPhase, view: &RetainedViewEntity, e: MainEntity) {
        match phase {
            DepthPhase::Shadow => self.shadow.get_mut(view).map(|p| p.remove(e)),
            DepthPhase::OpaquePrepass => self.opaque.get_mut(view).map(|p| p.remove(e)),
            DepthPhase::AlphaMaskPrepass => self.mask.get_mut(view).map(|p| p.remove(e)),
            DepthPhase::OpaqueDeferred => self.opaque_deferred.get_mut(view).map(|p| p.remove(e)),
            DepthPhase::AlphaMaskDeferred => self.mask_deferred.get_mut(view).map(|p| p.remove(e)),
        };
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        phase: DepthPhase,
        view: &RetainedViewEntity,
        pipeline: prism_bevy_compat::render::render_resource::CachedRenderPipelineId,
        material_group: Option<u32>,
        slabs: MeshSlabs,
        mesh: AssetId<Mesh>,
        entity: (Entity, MainEntity),
    ) -> bool {
        let bin = mesh.untyped();
        let ty = BinnedRenderPhaseType::NonMesh;
        let idx = InputUniformIndex::default();
        let opaque_key = |draw_function| OpaqueNoLightmap3dBatchSetKey {
            pipeline,
            draw_function,
            material_bind_group_index: material_group,
            slabs,
        };
        let opaque_bin = OpaqueNoLightmap3dBinKey { asset_id: bin };
        match phase {
            DepthPhase::Shadow => {
                let draw = self.draw_shadow.read().id::<DrawSurfaceInstancesDepth>();
                let Some(p) = self.shadow.get_mut(view) else {
                    return false;
                };
                p.add(
                    ShadowBatchSetKey {
                        pipeline,
                        draw_function: draw,
                        material_bind_group_index: material_group,
                        slabs,
                    },
                    ShadowBinKey { asset_id: bin },
                    entity,
                    idx,
                    ty,
                );
            }
            DepthPhase::OpaquePrepass => {
                let draw = self.draw_opaque.read().id::<DrawSurfaceInstancesDepth>();
                let Some(p) = self.opaque.get_mut(view) else {
                    return false;
                };
                p.add(opaque_key(draw), opaque_bin, entity, idx, ty);
            }
            DepthPhase::AlphaMaskPrepass => {
                let draw = self.draw_mask.read().id::<DrawSurfaceInstancesDepth>();
                let Some(p) = self.mask.get_mut(view) else {
                    return false;
                };
                p.add(opaque_key(draw), opaque_bin, entity, idx, ty);
            }
            DepthPhase::OpaqueDeferred => {
                let draw = self
                    .draw_opaque_deferred
                    .read()
                    .id::<DrawSurfaceInstancesDepth>();
                let Some(p) = self.opaque_deferred.get_mut(view) else {
                    return false;
                };
                p.add(opaque_key(draw), opaque_bin, entity, idx, ty);
            }
            DepthPhase::AlphaMaskDeferred => {
                let draw = self
                    .draw_mask_deferred
                    .read()
                    .id::<DrawSurfaceInstancesDepth>();
                let Some(p) = self.mask_deferred.get_mut(view) else {
                    return false;
                };
                p.add(opaque_key(draw), opaque_bin, entity, idx, ty);
            }
        }
        true
    }
}

/// Põe os desenhos instanciados nas fases de profundidade: sombras (toda view com
/// `LightEntity`) e prepass/G-buffer (câmeras com prepass).
#[allow(clippy::too_many_arguments)]
fn queue_surface_instances_depth(
    mut pipelines: InstancedMaterialPipelines,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    extracted: Res<ExtractedSurfaceInstances>,
    mut phases: DepthPhases,
    lights: Query<&ExtractedView, With<LightEntity>>,
    cameras: Query<(&ExtractedView, Has<DeferredPrepass>), Without<LightEntity>>,
    mut queued: Local<QueuedDepth>,
    mut reported: Local<bool>,
) {
    for (phase, view, e) in queued.0.drain(..) {
        phases.remove(phase, &view, e);
    }
    if extracted.0.is_empty() {
        return;
    }
    let views = lights
        .iter()
        .map(|v| (v, None))
        .chain(cameras.iter().map(|(v, d)| (v, Some(d))));
    for (view, deferred) in views {
        for item in &extracted.0 {
            // `deferred == None`: view de sombra.
            if deferred.is_none() && !item.shadow_caster {
                continue;
            }
            let Some(mesh) = meshes.get(item.mesh) else {
                continue;
            };
            let pipeline = match deferred {
                None => pipelines.specialize_shadow(view, item.material, mesh, &item.shaders),
                Some(d) => {
                    pipelines.specialize_prepass(view, d, item.material, mesh, &item.shaders)
                }
            };
            let pipeline = match pipeline {
                Ok(Some(p)) => p,
                Ok(None) => continue,
                Err(e) => {
                    report(&mut reported, e);
                    continue;
                }
            };
            let Some(slabs) = allocator.mesh_slabs(&item.mesh) else {
                continue;
            };
            let group = pipelines.material_bind_group_index(item.material);
            let main = MainEntity::from(item.main);
            if phases.add(
                pipeline.phase,
                &view.retained_view_entity,
                pipeline.id,
                group,
                slabs,
                item.mesh,
                (item.render, main),
            ) {
                queued
                    .0
                    .push((pipeline.phase, view.retained_view_entity, main));
            }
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
    pub(crate) args: PreparedArgs,
    /// Entra no prepass ou nas sombras: a contagem é copiada no `BeforePrepass`.
    pub(crate) depth_passes: bool,
}

/// Recursos de GPU do frame do caminho instanciado com material, por entidade do render world.
#[derive(Resource, Default)]
pub(crate) struct PreparedSurfaceInstances {
    pub(crate) items: HashMap<Entity, PreparedSurfaceItem>,
}

#[allow(clippy::too_many_arguments)]
fn prepare_surface_instances(
    device: Res<RenderDevice>,
    meshes: Res<RenderAssets<RenderMesh>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    allocator: Res<MeshAllocator>,
    bind_groups: InstanceMeshBindGroups,
    extracted: Res<ExtractedSurfaceInstances>,
    slots: Res<PrismViewSlots>,
    mut prepared: ResMut<PreparedSurfaceInstances>,
) {
    prepared.items.clear();
    for item in &extracted.0 {
        let Some(mesh) = meshes.get(item.mesh) else {
            continue;
        };
        let instance_bytes = buffers.get(item.instances).map_or(0, |b| b.buffer.size());
        let Some(args) = draw_args(
            &device,
            &allocator,
            item.mesh,
            mesh,
            item.count,
            &slots,
            instance_bytes,
        ) else {
            continue;
        };
        let Some(mesh_bind_group) = bind_groups.create(
            item.mesh,
            &item.transform,
            item.previous.as_ref(),
            item.shadow_receiver,
        ) else {
            continue;
        };
        prepared.items.insert(
            item.render,
            PreparedSurfaceItem {
                mesh: item.mesh,
                material: item.material,
                mesh_bind_group,
                args,
                depth_passes: item.depth_passes,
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

/// Prepass, G-buffer e sombras: os grupos de view do prepass do Bevy.
type DrawSurfaceInstancesDepth = (
    SetItemPipeline,
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    DrawSurfaceInstancesCommand,
);

struct DrawSurfaceInstancesCommand;

impl<P: PhaseItem> RenderCommand<P> for DrawSurfaceInstancesCommand {
    type Param = (
        SRes<PreparedSurfaceInstances>,
        SRes<MeshAllocator>,
        SRes<PrismViewSlots>,
        MaterialBindGroupParam,
    );
    type ViewQuery = Entity;
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        view: Entity,
        _: Option<()>,
        (prepared, allocator, slots, (materials, allocators)): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let prepared = prepared.into_inner();
        let allocator = allocator.into_inner();
        let Some(p) = prepared.items.get(&item.entity()) else {
            return RenderCommandResult::Skip;
        };
        let Some(offset) = p.args.offset_for(view, &slots) else {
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
        match p.args.indexed {
            Some(format) => {
                let Some(indices) = allocator.mesh_index_slice(&p.mesh) else {
                    return RenderCommandResult::Skip;
                };
                pass.set_index_buffer(indices.buffer.slice(..), format);
                pass.draw_indexed_indirect(&p.args.buffer, offset);
            }
            None => pass.draw_indirect(&p.args.buffer, offset),
        }
        RenderCommandResult::Success
    }
}
