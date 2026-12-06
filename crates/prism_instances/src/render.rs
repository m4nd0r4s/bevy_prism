//! Render world of [`GpuInstances`](crate::GpuInstances): extraction, pipeline specialized per
//! mesh/camera, bind groups, the copy of the indirect `instance_count` and the draw command.
//!
//! Recovery rules (phase-0 §3.4): the pipeline and the specialization cache are
//! `init_gpu_resource` resources (recreated in `RenderStartup` after a recover); the
//! args/params buffers and the bind groups are rebuilt every frame (a few bytes per entity), so
//! they never point to objects from an old device.

use std::num::NonZeroU64;

use bevy::camera::visibility::RenderLayers;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::{Read, SRes};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bytemuck::{Pod, Zeroable};
use prism_bevy_compat::mesh_render::{
    AddRenderCommand, CORE_3D_DEPTH_FORMAT, DrawFunctions, ExtractedView, MainEntity,
    MeshAllocator, MeshVertexBufferLayoutRef, PhaseItem, PhaseItemExtraIndex, RenderCommand,
    RenderCommandResult, RenderEntity, RenderMesh, RenderMeshBufferInfo, SetItemPipeline,
    SpecializedMeshPipeline, SpecializedMeshPipelineError, SpecializedMeshPipelines,
    TrackedRenderPass, Transparent3d, TransparentSortingInfo3d, ViewSortedRenderPhases,
};
use prism_bevy_compat::render::render_resource::{
    BlendComponent, BlendFactor, BlendOperation, BlendState, BufferInitDescriptor,
    ColorTargetState, ColorWrites, CompareFunction, DepthStencilState, FragmentState, IndexFormat,
    MultisampleState, PrimitiveState, PrimitiveTopology, RenderPipelineDescriptor, VertexState,
};
use prism_bevy_compat::render::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferUsages, Extract, GpuResourceAppExt, GpuShaderBuffer, PipelineCache, RenderAssets,
    RenderContext, RenderDevice, ShaderBuffer, ShaderStages, TextureFormat, ViewUniform,
    ViewUniformOffset, ViewUniforms, binding_types,
};
use prism_bevy_compat::schedule::{ExtractSchedule, Render, RenderSystems};
use prism_compute::{PrismResources, PrismViewSlots};

use crate::{
    GpuInstanceMaterial, GpuInstances, INSTANCES_SHADER, InstanceBlend, InstanceCount,
    InstanceLighting, ShadowSlots,
};

/// WGSL source of the built-in shader ([`INSTANCES_SHADER`]).
pub const INSTANCES_SHADER_SOURCE: &str = r#"// Prism: instanced drawing (GpuInstances), built-in shader.
struct View {
    clip_from_world: mat4x4<f32>,
    unjittered_clip_from_world: mat4x4<f32>,
    world_from_clip: mat4x4<f32>,
    world_from_view: mat4x4<f32>,
};

struct InstanceTransform {
    position_scale: vec4<f32>,
    color: vec4<f32>,
};

struct InstanceParams {
    world_from_local: mat4x4<f32>,
    // xyz: direction *towards* the light (normalized); w: ambient.
    light: vec4<f32>,
    // x: 1 = unlit; y: 1 = output the instance's alpha (alpha/additive blending).
    flags: vec4<u32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<storage, read> instances: array<InstanceTransform>;
@group(1) @binding(1) var<uniform> params: InstanceParams;

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vertex(@location(0) position: vec3<f32>, @builtin(instance_index) i: u32) -> VertexOutput {
    let inst = instances[i];
    let local = position * inst.position_scale.w + inst.position_scale.xyz;
    let world = params.world_from_local * vec4<f32>(local, 1.0);
    var out: VertexOutput;
    out.clip = view.clip_from_world * world;
    out.world = world.xyz;
    out.color = inst.color;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let alpha = select(1.0, in.color.a, params.flags.y != 0u);
    if params.flags.x != 0u {
        return vec4<f32>(in.color.rgb, alpha);
    }
    // Flat normal from the position derivatives, facing the camera.
    var n = normalize(cross(dpdx(in.world), dpdy(in.world)));
    let to_cam = view.world_from_view[3].xyz - in.world;
    if dot(n, to_cam) < 0.0 {
        n = -n;
    }
    let d = max(dot(n, params.light.xyz), 0.0);
    let k = params.light.w + (1.0 - params.light.w) * d;
    return vec4<f32>(in.color.rgb * k, alpha);
}
"#;

pub(crate) fn build_render_app(render_app: &mut SubApp) {
    if !render_app
        .world()
        .contains_resource::<DrawFunctions<Transparent3d>>()
    {
        warn!("PrismInstancesPlugin: no Bevy 3D pipeline (Core3d); GpuInstances does not draw");
        return;
    }
    render_app
        .init_resource::<ExtractedInstances>()
        .init_resource::<PreparedInstances>()
        .init_gpu_resource::<InstancesPipeline>()
        .init_gpu_resource::<SpecializedMeshPipelines<InstancesPipeline>>()
        .add_render_command::<Transparent3d, DrawGpuInstances>()
        .add_systems(ExtractSchedule, extract_instances)
        .add_systems(
            Render,
            (
                queue_instances.in_set(RenderSystems::QueueMeshes),
                prepare_instances.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

/// The shader's `InstanceParams` uniform.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct InstanceParams {
    world_from_local: [f32; 16],
    light: [f32; 4],
    flags: [u32; 4],
}

const PARAMS_SIZE: u64 = size_of::<InstanceParams>() as u64;

struct ExtractedItem {
    main: Entity,
    render: Entity,
    mesh: AssetId<Mesh>,
    instances: AssetId<ShaderBuffer>,
    count: ExtractedCount,
    params: InstanceParams,
    shader: Handle<Shader>,
    blend: InstanceBlend,
    center: Vec3,
    layers: RenderLayers,
}

#[derive(Clone, Copy)]
pub(crate) enum ExtractedCount {
    Fixed(u32),
    Indirect(AssetId<ShaderBuffer>, u64),
    /// `(counts, capacity per slot, shadow list, bytes per instance)`.
    PerView(AssetId<ShaderBuffer>, u32, ShadowSlots, u64),
}

impl ExtractedCount {
    pub(crate) fn of(inst: &GpuInstances) -> Self {
        match &inst.count {
            InstanceCount::Fixed(n) => Self::Fixed(*n),
            InstanceCount::Indirect { args, byte_offset } => {
                Self::Indirect(args.id(), *byte_offset)
            }
            InstanceCount::PerView {
                counts,
                capacity,
                shadows,
            } => Self::PerView(counts.id(), *capacity, *shadows, inst.instance_size()),
        }
    }
}

#[derive(Resource, Default)]
struct ExtractedInstances(Vec<ExtractedItem>);

type ExtractQuery<'a> = (
    Entity,
    &'a RenderEntity,
    &'a GpuInstances,
    &'a Mesh3d,
    &'a GlobalTransform,
    &'a InheritedVisibility,
    Option<&'a GpuInstanceMaterial>,
    Option<&'a RenderLayers>,
);

/// `true` if a view (a camera, or a light's shadow view: both carry the `RenderLayers` of their
/// main-world entity, none meaning layer 0) renders an entity on `item`'s layers.
///
/// `GpuInstances` entities skip Bevy's visibility pass (`NoFrustumCulling`, and the instances'
/// own queues), so the layers must be checked here: without it, every view drew every instanced
/// entity, and the offscreen presentation camera of the examples (layer 31 only) drew the whole
/// scene again, magnified, around its quad (prism-3xc.27).
pub(crate) fn view_sees(view: Option<&RenderLayers>, item: &RenderLayers) -> bool {
    view.unwrap_or(&RenderLayers::default()).intersects(item)
}

/// Entities with an `InstancedMaterial` go through the surface material path (`surface.rs`).
type ExtractFilter = Without<crate::surface::InstancedMaterial>;

fn extract_instances(
    mut out: ResMut<ExtractedInstances>,
    q: Extract<Query<ExtractQuery, ExtractFilter>>,
) {
    out.0.clear();
    for (main, render, inst, mesh, transform, visibility, material, layers) in &q {
        if !visibility.get() {
            continue;
        }
        let default_material = GpuInstanceMaterial::default();
        let material = material.unwrap_or(&default_material);
        let (light, unlit) = match material.lighting {
            InstanceLighting::Unlit => (Vec4::ZERO, 1),
            InstanceLighting::Lambert { direction, ambient } => (
                (-direction.normalize_or(Vec3::NEG_Y)).extend(ambient.clamp(0.0, 1.0)),
                0,
            ),
        };
        let count = ExtractedCount::of(inst);
        out.0.push(ExtractedItem {
            main,
            render: render.id(),
            mesh: mesh.id(),
            instances: inst.instances.id(),
            count,
            params: InstanceParams {
                world_from_local: transform.to_matrix().to_cols_array(),
                light: light.to_array(),
                flags: [
                    unlit,
                    u32::from(material.blend != InstanceBlend::Opaque),
                    0,
                    0,
                ],
            },
            shader: material.shader.clone().unwrap_or(INSTANCES_SHADER),
            blend: material.blend,
            center: transform.translation(),
            layers: layers.cloned().unwrap_or_default(),
        });
    }
}

// ---------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------

/// Layouts and default shader of the instanced draw.
#[derive(Resource)]
pub(crate) struct InstancesPipeline {
    view_layout: BindGroupLayoutDescriptor,
    instance_layout: BindGroupLayoutDescriptor,
}

impl FromWorld for InstancesPipeline {
    fn from_world(_world: &mut World) -> Self {
        let view_layout = BindGroupLayoutDescriptor::new(
            "prism_instances_view_layout",
            &BindGroupLayoutEntries::single(
                ShaderStages::VERTEX_FRAGMENT,
                binding_types::uniform_buffer::<ViewUniform>(true),
            ),
        );
        let instance_layout = BindGroupLayoutDescriptor::new(
            "prism_instances_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    binding_types::storage_buffer_read_only_sized(false, None),
                    binding_types::uniform_buffer_sized(false, NonZeroU64::new(PARAMS_SIZE)),
                ),
            ),
        );
        Self {
            view_layout,
            instance_layout,
        }
    }
}

/// Specialization key: camera format/MSAA, mesh topology, shader and blending.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct InstancesKey {
    format: TextureFormat,
    samples: u32,
    topology: PrimitiveTopology,
    strip_index_format: Option<IndexFormat>,
    shader: Handle<Shader>,
    blend: InstanceBlend,
}

impl SpecializedMeshPipeline for InstancesPipeline {
    type Key = InstancesKey;

    fn specialize(
        &self,
        key: Self::Key,
        layout: &MeshVertexBufferLayoutRef,
    ) -> Result<RenderPipelineDescriptor, SpecializedMeshPipelineError> {
        let vertex_layout = layout
            .0
            .get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?;
        Ok(RenderPipelineDescriptor {
            label: Some("prism_instances_pipeline".into()),
            layout: vec![self.view_layout.clone(), self.instance_layout.clone()],
            vertex: VertexState {
                shader: key.shader.clone(),
                entry_point: Some("vertex".into()),
                buffers: vec![vertex_layout],
                ..default()
            },
            fragment: Some(FragmentState {
                shader: key.shader.clone(),
                entry_point: Some("fragment".into()),
                targets: vec![Some(ColorTargetState {
                    format: key.format,
                    blend: match key.blend {
                        InstanceBlend::Opaque => None,
                        InstanceBlend::Alpha => Some(BlendState::ALPHA_BLENDING),
                        InstanceBlend::Additive => Some(BlendState {
                            color: BlendComponent {
                                src_factor: BlendFactor::SrcAlpha,
                                dst_factor: BlendFactor::One,
                                operation: BlendOperation::Add,
                            },
                            alpha: BlendComponent::OVER,
                        }),
                    },
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            primitive: PrimitiveState {
                topology: key.topology,
                strip_index_format: key.strip_index_format,
                // No face culling: triangle winding depends on the mesh and the scale.
                cull_mode: None,
                ..default()
            },
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                // Transparent: tests against the opaque depth, but does not write it.
                depth_write_enabled: Some(key.blend == InstanceBlend::Opaque),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: default(),
                bias: default(),
            }),
            multisample: MultisampleState {
                count: key.samples,
                ..default()
            },
            ..default()
        })
    }
}

// ---------------------------------------------------------------------------
// Queue (one Transparent3d item per entity and camera)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn queue_instances(
    draw_functions: Res<DrawFunctions<Transparent3d>>,
    pipeline: Res<InstancesPipeline>,
    mut pipelines: ResMut<SpecializedMeshPipelines<InstancesPipeline>>,
    cache: Res<PipelineCache>,
    meshes: Res<RenderAssets<RenderMesh>>,
    extracted: Res<ExtractedInstances>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(&ExtractedView, &Msaa, Option<&RenderLayers>)>,
    mut reported: Local<bool>,
) {
    if extracted.0.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawGpuInstances>();
    for (view, msaa, view_layers) in &views {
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
            let key = InstancesKey {
                format: view.target_format,
                samples: msaa.samples(),
                topology: mesh.primitive_topology(),
                strip_index_format: match mesh.primitive_topology() {
                    PrimitiveTopology::LineStrip | PrimitiveTopology::TriangleStrip => {
                        mesh.index_format()
                    }
                    _ => None,
                },
                shader: item.shader.clone(),
                blend: item.blend,
            };
            let pipeline_id = match pipelines.specialize(&cache, &pipeline, key, &mesh.layout) {
                Ok(id) => id,
                Err(e) => {
                    if !*reported {
                        *reported = true;
                        error!("GpuInstances: mesh without a compatible layout ({e})");
                    }
                    continue;
                }
            };
            phase.add_transient(Transparent3d {
                sorting_info: TransparentSortingInfo3d::Sorted {
                    mesh_center: item.center,
                    depth_bias: 0.0,
                },
                distance: 0.0,
                pipeline: pipeline_id,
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
// Preparation
// ---------------------------------------------------------------------------

struct PreparedItem {
    mesh: AssetId<Mesh>,
    bind_group: BindGroup,
    args: PreparedArgs,
}

/// The frame's GPU resources (render world), per render world entity.
#[derive(Resource, Default)]
pub(crate) struct PreparedInstances {
    view_bind_group: Option<BindGroup>,
    items: HashMap<Entity, PreparedItem>,
}

#[allow(clippy::too_many_arguments)]
fn prepare_instances(
    device: Res<RenderDevice>,
    pipeline: Res<InstancesPipeline>,
    cache: Res<PipelineCache>,
    view_uniforms: Res<ViewUniforms>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    extracted: Res<ExtractedInstances>,
    slots: Res<PrismViewSlots>,
    mut prepared: ResMut<PreparedInstances>,
) {
    let prepared = &mut *prepared;
    prepared.items.clear();
    prepared.view_bind_group = None;
    if extracted.0.is_empty() {
        return;
    }
    let Some(view_binding) = view_uniforms.uniforms.binding() else {
        return;
    };
    prepared.view_bind_group = Some(device.create_bind_group(
        Some("prism_instances_view_bind_group"),
        &cache.get_bind_group_layout(&pipeline.view_layout),
        &BindGroupEntries::single(view_binding),
    ));
    let instance_layout = cache.get_bind_group_layout(&pipeline.instance_layout);
    for item in &extracted.0 {
        let (Some(instances), Some(mesh)) = (buffers.get(item.instances), meshes.get(item.mesh))
        else {
            continue;
        };
        let Some(args) = draw_args(
            &device,
            &allocator,
            item.mesh,
            mesh,
            item.count,
            &slots,
            instances.buffer.size(),
        ) else {
            continue;
        };
        let params = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("prism_instances_params"),
            contents: bytemuck::bytes_of(&item.params),
            usage: BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(
            Some("prism_instances_bind_group"),
            &instance_layout,
            &BindGroupEntries::sequential((
                instances.buffer.as_entire_binding(),
                params.as_entire_binding(),
            )),
        );
        prepared.items.insert(
            item.render,
            PreparedItem {
                mesh: item.mesh,
                bind_group,
                args,
            },
        );
    }
}

/// Draw args of an item, per view slot (v0.3.2).
pub(crate) struct PreparedArgs {
    /// One `DrawIndexedIndirectArgs` (20 bytes) or `DrawIndirectArgs` (16) per entry, with the
    /// `instance_count` at byte 4 of each.
    pub(crate) buffer: Buffer,
    /// Bytes per entry.
    stride: u64,
    /// Entries (1 outside per-view mode; in it, the slots that fit in the instance buffer).
    entries: u32,
    pub(crate) indexed: Option<IndexFormat>,
    /// Where the counts come from.
    pub(crate) src: CountSrc,
    /// Per-view mode: the list of the shadow views.
    per_view: Option<ShadowSlots>,
}

/// Source of the counts copied on the GPU.
#[derive(Clone, Copy)]
pub(crate) enum CountSrc {
    /// Fixed count (nothing to copy).
    None,
    /// The `u32` at the given byte.
    Single(AssetId<ShaderBuffer>, u64),
    /// `counts[s]` for each slot `s`.
    PerView(AssetId<ShaderBuffer>),
}

impl PreparedArgs {
    /// Byte of the entry that view `view` draws (`None`: the view does not draw this item).
    pub(crate) fn offset_for(&self, view: Entity, slots: &PrismViewSlots) -> Option<u64> {
        let Some(shadows) = self.per_view else {
            return Some(0);
        };
        let slot = slots.slot(view)?;
        let info = slots.get(slot)?;
        let entry = match (info.kind.is_shadow(), shadows) {
            (true, ShadowSlots::Camera) => info.camera_slot?,
            _ => slot,
        };
        (entry < self.entries).then(|| u64::from(entry) * self.stride)
    }
}

/// Indirect draw args of `mesh` at its position in the mesh allocator, with the fixed
/// `instance_count` or 0 (indirect: copied later by [`copy_instance_counts`]). In per-view mode,
/// one entry per slot with `first_instance = slot * capacity`. `None` if the mesh is not in the
/// allocator.
pub(crate) fn draw_args(
    device: &RenderDevice,
    allocator: &MeshAllocator,
    mesh_id: AssetId<Mesh>,
    mesh: &RenderMesh,
    count: ExtractedCount,
    slots: &PrismViewSlots,
    instance_bytes: u64,
) -> Option<PreparedArgs> {
    let base_vertex = allocator.mesh_vertex_slice(&mesh_id)?.range.start;
    let (instance_count, src) = match count {
        ExtractedCount::Fixed(n) => (n, CountSrc::None),
        ExtractedCount::Indirect(id, offset) => (0, CountSrc::Single(id, offset)),
        ExtractedCount::PerView(id, ..) => (0, CountSrc::PerView(id)),
    };
    let (entries, capacity, per_view) = match count {
        ExtractedCount::PerView(_, capacity, shadows, size) => {
            if !device.features().contains(
                prism_bevy_compat::render::render_resource::WgpuFeatures::INDIRECT_FIRST_INSTANCE,
            ) {
                warn_once!(
                    "GpuInstances::per_view: the device lacks INDIRECT_FIRST_INSTANCE; views \
                     beyond the first would draw the list of slot 0, so they do not draw"
                );
                return None;
            }
            let fit = instance_bytes / (u64::from(capacity) * size.max(1));
            let n = (slots.len() as u64).min(fit) as u32;
            if (n as usize) < slots.len() {
                warn_once!(
                    "GpuInstances::per_view: {} views this frame, but the instance buffer only \
                     fits {fit} slots of {capacity}; the others do not draw",
                    slots.len()
                );
            }
            (n, capacity, Some(shadows))
        }
        _ => (1, 0, None),
    };
    let (one, indexed): (Vec<u32>, _) = match mesh.buffer_info {
        RenderMeshBufferInfo::Indexed {
            count,
            index_format,
        } => {
            let indices = allocator.mesh_index_slice(&mesh_id)?;
            (
                vec![count, instance_count, indices.range.start, base_vertex, 0],
                Some(index_format),
            )
        }
        RenderMeshBufferInfo::NonIndexed => (
            vec![mesh.vertex_count, instance_count, base_vertex, 0],
            None,
        ),
    };
    let stride = 4 * one.len() as u64;
    let mut args = Vec::with_capacity(one.len() * entries.max(1) as usize);
    for s in 0..entries.max(1) {
        let mut e = one.clone();
        // `first_instance` (last field): the start of the slot's list.
        *e.last_mut().unwrap() = s * capacity;
        args.extend(e);
    }
    let buffer = device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some("prism_instances_args"),
        contents: bytemuck::cast_slice(&args),
        usage: BufferUsages::INDIRECT | BufferUsages::COPY_DST,
    });
    Some(PreparedArgs {
        buffer,
        stride,
        entries,
        indexed,
        src,
        per_view,
    })
}

/// Copies the counts of `args` (from the user's buffer to the internal one).
fn copy_counts(ctx: &mut RenderContext, res: &PrismResources, args: &PreparedArgs) {
    let (id, pairs): (_, Vec<(u64, u64)>) = match args.src {
        CountSrc::None => return,
        CountSrc::Single(id, offset) => (id, vec![(offset, 4)]),
        CountSrc::PerView(id) => (
            id,
            (0..u64::from(args.entries))
                .map(|s| (4 * s, s * args.stride + 4))
                .collect(),
        ),
    };
    let Some(src) = res.buffer_by_id(id) else {
        return;
    };
    for (from, to) in pairs {
        if src.size() < from + 4 {
            continue;
        }
        ctx.command_encoder()
            .copy_buffer_to_buffer(src, from, &args.buffer, to, Some(4));
    }
}

/// Prism render system (`prism_instances::count`, `AfterPrepass`): copies the `instance_count`
/// of each user indirect buffer into the internal args buffer, for the draws that only enter the
/// main pass. The graph puts it after the kernels that write those buffers.
pub(crate) fn copy_instance_counts(
    mut ctx: RenderContext,
    res: PrismResources,
    prepared: Res<PreparedInstances>,
    surface: Option<Res<crate::surface::PreparedSurfaceInstances>>,
) {
    for item in prepared.items.values() {
        copy_counts(&mut ctx, &res, &item.args);
    }
    for item in surface.iter().flat_map(|s| s.items.values()) {
        if !item.depth_passes {
            copy_counts(&mut ctx, &res, &item.args);
        }
    }
}

/// Like [`copy_instance_counts`], in `BeforePrepass` (`prism_instances::count_depth`), for the
/// draws with a material that enter the prepass or shadows. Runs on every `BeforePrepass`
/// execution (cameras and auxiliary shadow views): the copy is idempotent and each view sees the
/// counts of whoever ran before it.
pub(crate) fn copy_depth_instance_counts(
    mut ctx: RenderContext,
    res: PrismResources,
    surface: Option<Res<crate::surface::PreparedSurfaceInstances>>,
) {
    for item in surface.iter().flat_map(|s| s.items.values()) {
        if item.depth_passes {
            copy_counts(&mut ctx, &res, &item.args);
        }
    }
}

// ---------------------------------------------------------------------------
// Draw
// ---------------------------------------------------------------------------

type DrawGpuInstances = (SetItemPipeline, DrawGpuInstancesCommand);

struct DrawGpuInstancesCommand;

impl<P: PhaseItem> RenderCommand<P> for DrawGpuInstancesCommand {
    type Param = (
        SRes<PreparedInstances>,
        SRes<MeshAllocator>,
        SRes<PrismViewSlots>,
    );
    type ViewQuery = (Entity, Read<ViewUniformOffset>);
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        (view, view_offset): (Entity, &'w ViewUniformOffset),
        _: Option<()>,
        (prepared, allocator, slots): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let prepared = prepared.into_inner();
        let allocator = allocator.into_inner();
        let (Some(view_bg), Some(p)) = (
            prepared.view_bind_group.as_ref(),
            prepared.items.get(&item.entity()),
        ) else {
            return RenderCommandResult::Skip;
        };
        let Some(vertices) = allocator.mesh_vertex_slice(&p.mesh) else {
            return RenderCommandResult::Skip;
        };
        let Some(offset) = p.args.offset_for(view, &slots) else {
            return RenderCommandResult::Skip;
        };
        pass.set_bind_group(0, view_bg, &[view_offset.offset]);
        pass.set_bind_group(1, &p.bind_group, &[]);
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
