//! Render world do [`GpuInstances`](crate::GpuInstances): extração, pipeline especializado por
//! mesh/câmera, bind groups, a cópia do `instance_count` indireto e o comando de desenho.
//!
//! Regras de recovery (fase-0 §3.4): o pipeline e o cache de especializações são recursos
//! `init_gpu_resource` (recriados no `RenderStartup` depois de um recover); os buffers de
//! argumentos/parâmetros e os bind groups são refeitos a cada frame (são poucos bytes por
//! entidade), então nunca apontam para objetos de um device antigo.

use std::num::NonZeroU64;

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
use prism_compute::PrismResources;

use crate::{
    GpuInstanceMaterial, GpuInstances, INSTANCES_SHADER, InstanceBlend, InstanceCount,
    InstanceLighting,
};

/// Fonte WGSL do shader embutido ([`INSTANCES_SHADER`]).
pub const INSTANCES_SHADER_SOURCE: &str = r#"// Prism: desenho instanciado (GpuInstances), shader embutido.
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
    // xyz: direção *para* a luz (normalizada); w: ambiente.
    light: vec4<f32>,
    // x: 1 = sem luz; y: 1 = devolve o alfa da instância (mistura alfa/aditiva).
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
    // Normal plana a partir das derivadas da posição, virada para a câmera.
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
        warn!("PrismInstancesPlugin: sem o pipeline 3D do Bevy (Core3d); GpuInstances não desenha");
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
// Extração
// ---------------------------------------------------------------------------

/// Uniform `InstanceParams` do shader.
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
}

#[derive(Clone, Copy)]
pub(crate) enum ExtractedCount {
    Fixed(u32),
    Indirect(AssetId<ShaderBuffer>, u64),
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
);

/// As entidades com `InstancedMaterial` vão pelo caminho do surface material (`surface.rs`).
type ExtractFilter = Without<crate::surface::InstancedMaterial>;

fn extract_instances(
    mut out: ResMut<ExtractedInstances>,
    q: Extract<Query<ExtractQuery, ExtractFilter>>,
) {
    out.0.clear();
    for (main, render, inst, mesh, transform, visibility, material) in &q {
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
        let count = match &inst.count {
            InstanceCount::Fixed(n) => ExtractedCount::Fixed(*n),
            InstanceCount::Indirect { args, byte_offset } => {
                ExtractedCount::Indirect(args.id(), *byte_offset)
            }
        };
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
        });
    }
}

// ---------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------

/// Layouts e shader padrão do desenho instanciado.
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

/// Chave de especialização: formato/MSAA da câmera, topologia da mesh, shader e mistura.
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
                // Sem culling de faces: o sentido dos triângulos depende da mesh e da escala.
                cull_mode: None,
                ..default()
            },
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                // Transparente: testa a profundidade dos opacos, mas não a escreve.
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
// Fila (um item Transparent3d por entidade e câmera)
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
    views: Query<(&ExtractedView, &Msaa)>,
    mut reported: Local<bool>,
) {
    if extracted.0.is_empty() {
        return;
    }
    let draw = draw_functions.read().id::<DrawGpuInstances>();
    for (view, msaa) in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        for item in &extracted.0 {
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
                        error!("GpuInstances: mesh sem layout compatível ({e})");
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
// Preparação
// ---------------------------------------------------------------------------

struct PreparedItem {
    mesh: AssetId<Mesh>,
    bind_group: BindGroup,
    /// Argumentos de desenho (indexado: 5 `u32`; senão 4), `instance_count` no byte 4.
    args: Buffer,
    indexed: Option<IndexFormat>,
    /// Origem da contagem indireta (buffer, byte).
    count_src: Option<(AssetId<ShaderBuffer>, u64)>,
}

/// Recursos de GPU do frame (render world), por entidade do render world.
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
        let Some((args, indexed)) = draw_args(&device, &allocator, item.mesh, mesh, item.count)
        else {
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
        let count_src = match item.count {
            ExtractedCount::Indirect(id, offset) => Some((id, offset)),
            ExtractedCount::Fixed(_) => None,
        };
        prepared.items.insert(
            item.render,
            PreparedItem {
                mesh: item.mesh,
                bind_group,
                args,
                indexed,
                count_src,
            },
        );
    }
}

/// Argumentos de desenho indireto (indexado: 5 `u32`; senão 4) de `mesh` na posição dela no
/// mesh allocator, com o `instance_count` fixo ou 0 (indireto: copiado depois por
/// [`copy_instance_counts`]). `None` se a mesh não estiver no alocador.
pub(crate) fn draw_args(
    device: &RenderDevice,
    allocator: &MeshAllocator,
    mesh_id: AssetId<Mesh>,
    mesh: &RenderMesh,
    count: ExtractedCount,
) -> Option<(Buffer, Option<IndexFormat>)> {
    let base_vertex = allocator.mesh_vertex_slice(&mesh_id)?.range.start;
    let instance_count = match count {
        ExtractedCount::Fixed(n) => n,
        ExtractedCount::Indirect(..) => 0,
    };
    let (args, indexed): (Vec<u32>, _) = match mesh.buffer_info {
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
    let args = device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some("prism_instances_args"),
        contents: bytemuck::cast_slice(&args),
        usage: BufferUsages::INDIRECT | BufferUsages::COPY_DST,
    });
    Some((args, indexed))
}

/// Sistema de render do Prism (`prism_instances::count`, `AfterPrepass`): copia o
/// `instance_count` de cada buffer indireto do usuário para o buffer de argumentos interno. O
/// grafo põe-no depois dos kernels que escrevem esses buffers.
pub(crate) fn copy_instance_counts(
    mut ctx: RenderContext,
    res: PrismResources,
    prepared: Res<PreparedInstances>,
    surface: Option<Res<crate::surface::PreparedSurfaceInstances>>,
) {
    let plain = prepared.items.values().map(|i| (i.count_src, &i.args));
    let surface = surface
        .iter()
        .flat_map(|s| s.items.values().map(|i| (i.count_src, &i.args)))
        .collect::<Vec<_>>();
    for (count_src, args) in plain.chain(surface) {
        let Some((id, offset)) = count_src else {
            continue;
        };
        let Some(src) = res.buffer_by_id(id) else {
            continue;
        };
        if src.size() < offset + 4 {
            continue;
        }
        ctx.command_encoder()
            .copy_buffer_to_buffer(src, offset, args, 4, Some(4));
    }
}

// ---------------------------------------------------------------------------
// Desenho
// ---------------------------------------------------------------------------

type DrawGpuInstances = (SetItemPipeline, DrawGpuInstancesCommand);

struct DrawGpuInstancesCommand;

impl<P: PhaseItem> RenderCommand<P> for DrawGpuInstancesCommand {
    type Param = (SRes<PreparedInstances>, SRes<MeshAllocator>);
    type ViewQuery = Read<ViewUniformOffset>;
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        view_offset: &'w ViewUniformOffset,
        _: Option<()>,
        (prepared, allocator): SystemParamItem<'w, '_, Self::Param>,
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
        pass.set_bind_group(0, view_bg, &[view_offset.offset]);
        pass.set_bind_group(1, &p.bind_group, &[]);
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
