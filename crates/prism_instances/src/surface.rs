//! `GpuInstances` drawn with a surface material (prism-aov.21, `docs/phase-3-design.md`
//! §3.8): Prism's own instanced path, in the main pass, the prepass and shadows.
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
//!     #[storage(read)] blades: GpuBuffer<Blade>, // the SAME buffer as the GpuInstances
//! }
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets, mut grass: ResMut<Assets<Grass>>,
//!          mut meshes: ResMut<Assets<Mesh>>) {
//!     let visible = gpu.buffer_uninit::<Blade>(100_000);
//!     let args = gpu.buffer(vec![0u32; 5]); // a culling kernel writes args[1]
//!     let material = grass.add(Grass { base: Vec4::new(0.2, 0.6, 0.1, 1.0), blades: visible.clone() });
//!     commands.spawn((
//!         Mesh3d(meshes.add(Cuboid::new(0.02, 0.5, 0.02))),
//!         GpuInstances::indirect(&visible, &args),
//!         InstancedMaterial::new(material), // not MeshMaterial3d: Bevy would draw 1 copy
//!     ));
//! }
//! // app.add_surface_material::<Grass>() + PrismInstancesPlugin
//! # fn main() {}
//! ```
//!
//! ```wesl
//! // assets/materials/grass.wesl: the same surface()/vertex() as a regular mesh
//! fn vertex(in: VertexInput) -> VertexOut {
//!     let b = grass::blades[in.instance_index];   // instance of the draw (regular mesh: 0)
//!     var out = default_vertex(in);
//!     out.world_position += b.position;
//!     return out;
//! }
//! ```
//!
//! # Contract
//!
//! - `VertexInput.instance_index` and `SurfaceInput.instance_index` = index of the instance in
//!   the draw (`0..instance_count`); on a regular mesh, 0. The instance data comes from a
//!   material `#[storage(read)]` bound to the same `GpuBuffer` as the [`GpuInstances`].
//! - `world_from_local` is the **entity's** transform (the same for all instances): `vertex()`
//!   is what positions each instance. Without `vertex()`, they all overlap.
//! - `tag` = 0 (no per-instance `MeshTag`/`#[instance]`).
//! - Def `PRISM_GPU_INSTANCES` in both stages (contract §2.3).
//!
//! # Passes (v0.3.2, prism-aov.22)
//!
//! - **Main pass** (forward), in the `Transparent3d` phase (sorted by the entity's center), after
//!   the opaque ones, with depth writes and no blending for opaque materials. A deferred
//!   material on a deferred camera does not enter here (the G-buffer handles it).
//! - **Prepass** (depth, normal, motion) and **G-buffer** (deferred), in the binned phases
//!   `Opaque3dPrepass`/`AlphaMask3dPrepass`/`Opaque3dDeferred`/`AlphaMask3dDeferred`, if the
//!   material has `prepass` (default) and the camera has the prepass: SSAO and TAA see the
//!   instances.
//! - **Shadows** (directional cascades and point/spot light faces), in the `Shadow` phase, if
//!   the material has `shadows` (default) and the entity has no `NotShadowCaster`.
//! - The indirect count is copied in `BeforePrepass` (before shadows and the prepass) when the
//!   material enters any of them; otherwise in `AfterPrepass`, as in v0.3.
//! - Per-view culling (camera and shadow): [`GpuInstances::per_view`] + a `#[view]` job with
//!   `#[view(info)]` (and `RunInShadowViews` for shadows); see `prism_compute::views`.
//!
//! # Limitations
//!
//! - Motion vectors (v0.4, prism-aov.45): `previous_world_from_local` is the entity's transform
//!   in the previous frame (Bevy's `PreviousGlobalTransform`), so the entity's motion is
//!   included, as on a regular mesh; so is the motion from `vertex()`. The motion of each
//!   instance that only exists in the buffer (a kernel that moves the instances) has no
//!   "previous frame": it is left out, as in a `vertex()` that reads a compute buffer (Phase 3
//!   R8).
//! - Meshes with morph targets or skinning are not supported (error in the log).
//! - No Bevy frustum culling (`NoFrustumCulling`): culling is a kernel's job.

use bevy::asset::UntypedHandle;
use bevy::camera::visibility::RenderLayers;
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
use crate::render::{ExtractedCount, PreparedArgs, draw_args, view_sees};

/// The surface material of a [`GpuInstances`] (instead of `MeshMaterial3d`, which would make
/// Bevy draw the entity once through the regular path). See the [module](self).
#[derive(Component, Clone, Debug)]
pub struct InstancedMaterial {
    material: UntypedHandle,
    name: &'static str,
    shaders: InstancedShaders,
    /// The material enters the prepass or shadows (`#[material(prepass, shadows)]`).
    depth_passes: bool,
}

impl InstancedMaterial {
    /// Draws the instances with `material` (registered with `add_surface_material::<M>()`).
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

    /// The material asset.
    pub fn material(&self) -> &UntypedHandle {
        &self.material
    }

    /// Name of the material (`SurfaceMaterial::NAME`).
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The material enters the prepass or shadows: the count and the culling must be ready in
    /// `BeforePrepass`.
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
        warn!("InstancedMaterial: no Bevy PbrPlugin/prepass; main pass only");
    }
}

use prism_bevy_compat::mesh_render::AddRenderCommand;
use prism_bevy_compat::schedule::{ExtractSchedule, Render, RenderSystems};

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

struct SurfaceItem {
    main: Entity,
    render: Entity,
    mesh: AssetId<Mesh>,
    material: bevy::asset::UntypedAssetId,
    instances: AssetId<prism_bevy_compat::render::ShaderBuffer>,
    count: ExtractedCount,
    transform: GlobalTransform,
    /// The previous frame's transform (motion vectors; prism-aov.45).
    previous: Option<PreviousGlobalTransform>,
    shadow_receiver: bool,
    shadow_caster: bool,
    depth_passes: bool,
    shaders: InstancedShaders,
    layers: RenderLayers,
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
    Option<&'a RenderLayers>,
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
        layers,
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
            layers: layers.cloned().unwrap_or_default(),
        });
    }
}

// ---------------------------------------------------------------------------
// Queue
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
    views: Query<(&ExtractedView, Has<DeferredPrepass>, Option<&RenderLayers>)>,
    mut reported: Local<bool>,
) {
    if extracted.0.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawSurfaceInstances>();
    for (view, deferred, view_layers) in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        for item in &extracted.0 {
            if !view_sees(view_layers, &item.layers) {
                continue;
            }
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

/// Items already put into the binned phases (which are retained across frames): removed and
/// re-added every frame.
#[derive(Default)]
struct QueuedDepth(Vec<(DepthPhase, RetainedViewEntity, MainEntity)>);

/// The binned depth phases.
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

/// A camera view of the depth queue: the view, whether it has a G-buffer, its render layers.
type DepthCameraItem = (
    &'static ExtractedView,
    Has<DeferredPrepass>,
    Option<&'static RenderLayers>,
);

/// Puts the instanced draws into the depth phases: shadows (every view with `LightEntity`) and
/// prepass/G-buffer (cameras with a prepass).
#[allow(clippy::too_many_arguments)]
fn queue_surface_instances_depth(
    mut pipelines: InstancedMaterialPipelines,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    extracted: Res<ExtractedSurfaceInstances>,
    mut phases: DepthPhases,
    lights: Query<(&ExtractedView, Option<&RenderLayers>), With<LightEntity>>,
    cameras: Query<DepthCameraItem, Without<LightEntity>>,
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
        .map(|(v, l)| (v, None, l))
        .chain(cameras.iter().map(|(v, d, l)| (v, Some(d), l)));
    for (view, deferred, view_layers) in views {
        for item in &extracted.0 {
            if !view_sees(view_layers, &item.layers) {
                continue;
            }
            // `deferred == None`: shadow view.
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
// Preparation
// ---------------------------------------------------------------------------

pub(crate) struct PreparedSurfaceItem {
    mesh: AssetId<Mesh>,
    material: bevy::asset::UntypedAssetId,
    mesh_bind_group: BindGroup,
    pub(crate) args: PreparedArgs,
    /// Enters the prepass or shadows: the count is copied in `BeforePrepass`.
    pub(crate) depth_passes: bool,
}

/// The frame's GPU resources for the instanced material path, per render world entity.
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
// Draw
// ---------------------------------------------------------------------------

type DrawSurfaceInstances = (
    SetItemPipeline,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    DrawSurfaceInstancesCommand,
);

/// Prepass, G-buffer and shadows: Bevy's prepass view groups.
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

/// The original [`InstancedMaterial`] of a quarantined entity.
#[derive(Component, Clone, Debug)]
pub struct InstancedQuarantined(pub InstancedMaterial);

/// Material quarantine on the instanced path (prism-0cz.46, `docs/phase-5-design.md` §5.6): a GPU
/// error attributed to the material (`prism_material_<name>_instanced_<pass>`) takes the
/// [`InstancedMaterial`] off the entities (the instances stop drawing; the app keeps running) and
/// marks them with `prism_material::MaterialQuarantine`. The checkerboard of the other paths needs
/// a mesh that draws without the material's own placements, which the instanced ones have to
/// supply. The fix (`MaterialFixed`: the asset or the user module was modified) or a
/// `RestoreQuarantined` puts the component back.
pub(crate) fn quarantine_instanced(
    log: Option<Res<prism_gpu::GpuErrorLog>>,
    entities: Query<(Entity, &InstancedMaterial)>,
    mut seen: Local<u64>,
    mut commands: Commands,
) {
    use prism_material::error_material::{new_quarantined_owners, owns_label};
    let Some(log) = log else {
        return;
    };
    let owners = new_quarantined_owners(&log, &mut seen);
    if owners.is_empty() {
        return;
    }
    let mut hit: std::collections::BTreeSet<&'static str> = Default::default();
    for (e, m) in &entities {
        let Some(owner) = owners.iter().find(|o| owns_label(m.name(), o)) else {
            continue;
        };
        commands.entity(e).remove::<InstancedMaterial>().insert((
            InstancedQuarantined(m.clone()),
            prism_material::MaterialQuarantine {
                owner: owner.clone(),
                material: m.name(),
            },
        ));
        hit.insert(m.name());
    }
    for name in hit {
        warn!(
            "prism: instanced material `{name}` quarantined; its instances stop drawing until the \
             fix (asset or module modified)"
        );
    }
}

/// The way back of [`quarantine_instanced`].
pub(crate) fn restore_instanced(
    mut requests: MessageReader<prism_material::RestoreQuarantined>,
    mut fixed: MessageReader<prism_material::MaterialFixed>,
    entities: Query<(Entity, &InstancedQuarantined)>,
    mut commands: Commands,
) {
    let all: Vec<_> = requests.read().map(|r| r.0.clone()).collect();
    let fixed: Vec<&'static str> = fixed.read().map(|f| f.0).collect();
    for (e, q) in &entities {
        let name = q.0.name();
        let asked = all.iter().any(|r| r.as_deref().is_none_or(|n| n == name));
        if asked || fixed.contains(&name) {
            commands
                .entity(e)
                .remove::<(InstancedQuarantined, prism_material::MaterialQuarantine)>()
                .insert(q.0.clone());
        }
    }
}
