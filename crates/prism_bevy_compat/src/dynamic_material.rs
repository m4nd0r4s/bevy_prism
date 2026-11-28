//! Material apagado com layout **por asset** (`docs/phase-4-design.md` §2.4, spike P4a): o
//! backend do `DynamicSurfaceMaterial` do `prism_asset`, pelo mesmo caminho do exemplo
//! `shader_advanced/manual_material.rs` do Bevy 0.20.1 (sem `impl Material`).
//!
//! O `prism_asset` descreve cada asset ([`ErasedSurfaceSource::describe`]: layout exato, recursos,
//! shaders, estado de render e chave) e a especialização ([`ErasedSurfaceSource::specialize`]); esta
//! crate monta o `PreparedMaterial` com `MaterialProperties` por asset, como o `prepare_asset` do
//! `MaterialPlugin<M>` (`bevy_pbr/material.rs:1673-1790`): as 11 draw functions (main, prepass,
//! deferred e sombra), o `base_specialize` do Bevy e um `prepass_specialize` igual ao privado do
//! Bevy (`bevy_pbr/material.rs:1565-1590`). A extração para `RenderMaterialInstances` e as
//! specializations sujas seguem `extract_mesh_materials`/`check_entities_needing_specialization`.
//!
//! Frágil a mudanças do Bevy (R2 da Fase 4): é o motivo de os testes `dynamic_*` compararem o
//! dinâmico com o material tipado (golden `Exact`) em todos os passes.

use std::any::{Any, TypeId};
use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::prelude::AssetChanged;
use bevy::asset::{AsAssetId, AssetEventSystems};
use bevy::camera::visibility::ViewVisibility;
use bevy::core_pipeline::core_3d::{AlphaMask3d, Opaque3d, Transparent3d};
use bevy::core_pipeline::deferred::{AlphaMask3dDeferred, Opaque3dDeferred};
use bevy::core_pipeline::prepass::{AlphaMask3dPrepass, Opaque3dPrepass};
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::{SRes, SResMut};
use bevy::material::key::{ErasedMaterialKey, ErasedMaterialPipelineKey, ErasedMeshPipelineKey};
use bevy::material::labels::DrawFunctionLabel;
use bevy::material::{MaterialProperties, RenderPhaseType};
use bevy::mesh::{Mesh3d, MeshVertexBufferLayoutRef};
use bevy::pbr::{
    DeferredAlphaMaskDrawFunction, DeferredOpaqueDrawFunction, DeferredVertexShader,
    DrawDepthOnlyPrepass, DrawMaterial, DrawPrepass, MainPassAlphaMaskDrawFunction,
    MainPassOpaqueDrawFunction, MainPassTransmissiveDrawFunction, MainPassTransparentDrawFunction,
    MaterialExtractionSystems, MaterialFragmentShader, MaterialVertexShader, MeshPipelineKey,
    PreparedMaterial, PrepassAlphaMaskDrawFunction, PrepassFragmentShader,
    PrepassOpaqueDepthOnlyDrawFunction, PrepassOpaqueDrawFunction, PrepassPipeline,
    PrepassPipelineSpecializer, PrepassVertexShader, RenderMaterialInstance,
    RenderMaterialInstances, Shadow, ShadowsDepthOnlyDrawFunction, ShadowsDrawFunction,
    Transmissive3d, base_specialize, late_sweep_material_instances,
};
use bevy::platform::collections::hash_map::Entry;
use bevy::prelude::*;
use bevy::render::camera::{DirtySpecializationSystems, DirtySpecializations};
use bevy::render::erased_render_asset::{
    ErasedRenderAsset, ErasedRenderAssetPlugin, PrepareAssetError,
};
use bevy::render::material_bind_groups::{
    MaterialBindGroupAllocator, MaterialBindGroupAllocators, RenderMaterialBindings,
};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::DrawFunctions;
use bevy::render::render_resource::{
    BindGroupBuilder, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType,
    BufferBindingType, BufferInitDescriptor, BufferUsages, CachedRenderPipelineId, PipelineCache,
    RenderPipelineDescriptor, SamplerBindingType, ShaderStages, SpecializedMeshPipelineError,
    SpecializedMeshPipelines, TextureSampleType, TextureViewDimension, UnpreparedBindingResource,
    UnpreparedBindingResources,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{FallbackImage, GpuImage};
use bevy::render::{Extract, ExtractSchedule, RenderApp, RenderStartup};
use bevy::utils::Parallel;

pub use bevy::material::{AlphaMode, OpaqueRendererMethod};

/// Dimensão de uma textura do material (`#[texture(dim = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceTextureDim {
    /// `texture_2d<f32>`.
    #[default]
    D2,
    /// `texture_cube<f32>`.
    Cube,
    /// `texture_3d<f32>`.
    D3,
    /// `texture_2d_array<f32>`.
    D2Array,
}

impl SurfaceTextureDim {
    fn view(self) -> TextureViewDimension {
        match self {
            Self::D2 => TextureViewDimension::D2,
            Self::Cube => TextureViewDimension::Cube,
            Self::D3 => TextureViewDimension::D3,
            Self::D2Array => TextureViewDimension::D2Array,
        }
    }

    /// Nome WGSL da dimensão (`2d`, `cube`, `3d`, `2d_array`).
    pub fn wgsl(self) -> &'static str {
        match self {
            Self::D2 => "2d",
            Self::Cube => "cube",
            Self::D3 => "3d",
            Self::D2Array => "2d_array",
        }
    }

    /// Inverso de [`Self::wgsl`].
    pub fn from_wgsl(s: &str) -> Option<Self> {
        Some(match s {
            "2d" => Self::D2,
            "cube" => Self::Cube,
            "3d" => Self::D3,
            "2d_array" => Self::D2Array,
            _ => return None,
        })
    }
}

/// Um binding do grupo do material de um asset apagado.
#[derive(Clone, Debug, PartialEq)]
pub enum ErasedBinding {
    /// `var<uniform>` com os bytes já no layout WGSL.
    Uniform {
        /// `@binding`.
        binding: u32,
        /// Bytes do uniform (layout `uniform`).
        bytes: Vec<u8>,
    },
    /// Textura amostrada (`binding`) + o sampler da imagem (`binding + 1`), como o
    /// `#[texture(N)] #[sampler(N + 1)]` do `AsBindGroup`. `None` → `FallbackImage`.
    Texture {
        /// `@binding` da textura (o sampler fica em `binding + 1`).
        binding: u32,
        /// Dimensão.
        dim: SurfaceTextureDim,
        /// Imagem (`None` → fallback).
        image: Option<AssetId<Image>>,
    },
    /// `var<storage, read_write>` só no fragment (o buffer de debug da Fase 4, §4.1).
    FragmentStorage {
        /// `@binding`.
        binding: u32,
        /// O buffer (tem de estar na GPU; senão o prepare tenta no próximo frame).
        buffer: AssetId<ShaderBuffer>,
    },
}

/// Layout exato do grupo do material para `bindings` (mesmas visibilidades e tipos que o
/// `#[derive(AsBindGroup)]` gera para `#[uniform]`, `#[texture]` e `#[sampler]`).
pub fn layout_for(label: &str, bindings: &[ErasedBinding]) -> BindGroupLayoutDescriptor {
    let mut entries = Vec::new();
    for b in bindings {
        match b {
            ErasedBinding::Uniform { binding, bytes } => entries.push(BindGroupLayoutEntry {
                binding: *binding,
                visibility: ShaderStages::FRAGMENT | ShaderStages::VERTEX | ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(bytes.len() as u64),
                },
                count: None,
            }),
            ErasedBinding::Texture { binding, dim, .. } => {
                entries.push(BindGroupLayoutEntry {
                    binding: *binding,
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: dim.view(),
                        multisampled: false,
                    },
                    count: None,
                });
                entries.push(BindGroupLayoutEntry {
                    binding: binding + 1,
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                });
            }
            ErasedBinding::FragmentStorage { binding, .. } => entries.push(BindGroupLayoutEntry {
                binding: *binding,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        }
    }
    BindGroupLayoutDescriptor::new(label.to_string(), &entries)
}

/// Descrição de um asset apagado ([`ErasedSurfaceSource::describe`]).
#[derive(Clone, Debug)]
pub struct ErasedSurfaceDesc<K> {
    /// Rótulo do layout (`<nome>_material`).
    pub label: String,
    /// Bindings, na ordem do layout.
    pub bindings: Vec<ErasedBinding>,
    /// `AlphaMode` desta instância.
    pub alpha_mode: AlphaMode,
    /// Caminho dos opacos (`Auto` → `DefaultOpaqueRendererMethod`).
    pub opaque_render_method: OpaqueRendererMethod,
    /// `Material::depth_bias` (ordem dos transparentes).
    pub depth_bias: f32,
    /// Lê a `ViewTransmissionTexture` (fase `Transmissive3d`).
    pub reads_view_transmission_texture: bool,
    /// `Material::enable_prepass`.
    pub prepass: bool,
    /// `Material::enable_shadows`.
    pub shadows: bool,
    /// `Material::enable_oit`.
    pub oit: bool,
    /// Vertex (main, prepass, deferred e sombras).
    pub vertex_shader: Handle<Shader>,
    /// Fragment do main pass e do G-buffer.
    pub fragment_shader: Handle<Shader>,
    /// Fragment do prepass e das sombras.
    pub prepass_fragment_shader: Handle<Shader>,
    /// Chave do pipeline (entra no `ErasedMaterialKey`; inclua o id da definição).
    pub key: K,
}

/// Um tipo de asset desenhado pelo caminho apagado. Implementado pelo `prism_asset`.
pub trait ErasedSurfaceSource: Asset + Clone {
    /// Chave do pipeline.
    type Key: Clone + Hash + PartialEq + Eq + Send + Sync + 'static;
    /// Rótulo do alocador de bind groups.
    const ALLOCATOR_LABEL: &'static str;
    /// Descrição deste asset (chamada a cada `prepare_asset`).
    fn describe(&self) -> ErasedSurfaceDesc<Self::Key>;
    /// Especialização do pipeline (o `Material::specialize` do tipado), em todos os passes.
    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        mesh_key: MeshPipelineKey,
        key: &Self::Key,
    ) -> Result<(), SpecializedMeshPipelineError>;
}

/// Marcador do `ErasedRenderAsset` (a regra do órfão impede o impl direto no tipo do usuário,
/// como o `MeshMaterial3d<M>` do Bevy).
pub struct ErasedSurface<T>(PhantomData<T>);

fn user_specialize<T: ErasedSurfaceSource>(
    _pipeline: &dyn Any,
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    key: ErasedMaterialPipelineKey,
) -> Result<(), SpecializedMeshPipelineError> {
    let k: T::Key = key.material_key.to_key();
    T::specialize(descriptor, layout, key.mesh_key.downcast(), &k)
}

/// Igual ao `prepass_specialize` privado do `bevy_pbr` 0.20.1 (`material.rs:1565-1590`).
fn prepass_specialize(
    world: &mut World,
    key: &ErasedMaterialPipelineKey,
    layout: &MeshVertexBufferLayoutRef,
    properties: &Arc<MaterialProperties>,
) -> Result<CachedRenderPipelineId, SpecializedMeshPipelineError> {
    if let Some(pipelines) =
        world.get_resource::<SpecializedMeshPipelines<PrepassPipelineSpecializer>>()
        && let Some(id) = pipelines.get_pipeline(key, layout)
    {
        return Ok(id);
    }
    world.resource_scope(
        |world, mut pipelines: Mut<SpecializedMeshPipelines<PrepassPipelineSpecializer>>| {
            let prepass_pipeline = world.resource::<PrepassPipeline>().clone();
            let pipeline_cache = world.resource::<PipelineCache>();
            let specializer = PrepassPipelineSpecializer {
                pipeline: prepass_pipeline,
                properties: properties.clone(),
            };
            pipelines.specialize(pipeline_cache, &specializer, key.clone(), layout)
        },
    )
}

type DrawFns = (
    SRes<DrawFunctions<Opaque3d>>,
    SRes<DrawFunctions<AlphaMask3d>>,
    SRes<DrawFunctions<Transmissive3d>>,
    SRes<DrawFunctions<Transparent3d>>,
    SRes<DrawFunctions<Opaque3dPrepass>>,
    SRes<DrawFunctions<AlphaMask3dPrepass>>,
    SRes<DrawFunctions<Opaque3dDeferred>>,
    SRes<DrawFunctions<AlphaMask3dDeferred>>,
    SRes<DrawFunctions<Shadow>>,
);

impl<T: ErasedSurfaceSource> ErasedRenderAsset for ErasedSurface<T> {
    type SourceAsset = T;
    type ErasedAsset = PreparedMaterial;
    type Param = (
        SRes<RenderDevice>,
        SRes<RenderAssets<GpuImage>>,
        SRes<RenderAssets<GpuShaderBuffer>>,
        SRes<FallbackImage>,
        SRes<bevy::pbr::DefaultOpaqueRendererMethod>,
        SResMut<MaterialBindGroupAllocators>,
        SResMut<RenderMaterialBindings>,
        DrawFns,
    );

    fn prepare_asset(
        source: Self::SourceAsset,
        asset_id: AssetId<Self::SourceAsset>,
        (device, images, shader_buffers, fallback, default_method, allocators, bindings, draw): &mut SystemParamItem<
            Self::Param,
        >,
    ) -> Result<Self::ErasedAsset, PrepareAssetError<Self::SourceAsset>> {
        let desc = source.describe();
        let layout = layout_for(&desc.label, &desc.bindings);

        // Recursos (o que o `build_bind_group` do `AsBindGroup` faria).
        let mut resources = Vec::new();
        for b in &desc.bindings {
            match b {
                ErasedBinding::Uniform { binding, bytes } => {
                    let buffer = device.create_buffer_with_data(&BufferInitDescriptor {
                        label: None,
                        usage: BufferUsages::UNIFORM,
                        contents: bytes,
                    });
                    resources.push((*binding, UnpreparedBindingResource::Buffer(buffer)));
                }
                ErasedBinding::Texture {
                    binding,
                    dim,
                    image,
                } => {
                    let fb = match dim {
                        SurfaceTextureDim::D2 => &fallback.d2,
                        SurfaceTextureDim::Cube => &fallback.cube,
                        SurfaceTextureDim::D3 => &fallback.d3,
                        SurfaceTextureDim::D2Array => &fallback.d2_array,
                    };
                    let (view, sampler) = match image {
                        Some(id) => match images.get(*id) {
                            Some(img) => (img.texture_view.clone(), img.sampler.clone()),
                            None => return Err(PrepareAssetError::RetryNextUpdate(source)),
                        },
                        None => (fb.texture_view.clone(), fb.sampler.clone()),
                    };
                    resources.push((
                        *binding,
                        UnpreparedBindingResource::TextureView(dim.view(), view),
                    ));
                    resources.push((
                        binding + 1,
                        UnpreparedBindingResource::Sampler(SamplerBindingType::Filtering, sampler),
                    ));
                }
                ErasedBinding::FragmentStorage { binding, buffer } => {
                    let Some(b) = shader_buffers.get(*buffer) else {
                        return Err(PrepareAssetError::RetryNextUpdate(source));
                    };
                    resources.push((
                        *binding,
                        UnpreparedBindingResource::Buffer(b.buffer.clone()),
                    ));
                }
            }
        }
        let mut unprepared = BindGroupBuilder {
            binding_resources: UnpreparedBindingResources(resources),
            data_buffer: Vec::new(),
        };
        let Some(allocator) = allocators.get_mut(&TypeId::of::<T>()) else {
            return Err(PrepareAssetError::RetryNextUpdate(source));
        };
        let binding = match bindings.entry(asset_id.into()) {
            Entry::Occupied(mut e) => {
                allocator.free(*e.get());
                let new = allocator.allocate_unprepared(&mut unprepared, &layout);
                *e.get_mut() = new;
                new
            }
            Entry::Vacant(e) => *e.insert(allocator.allocate_unprepared(&mut unprepared, &layout)),
        };

        let (
            opaque,
            mask,
            transmissive,
            transparent,
            pre_opaque,
            pre_mask,
            def_opaque,
            def_mask,
            shadow,
        ) = draw;
        let draw_functions = [
            (
                MainPassOpaqueDrawFunction.intern(),
                opaque.read().id::<DrawMaterial>(),
            ),
            (
                MainPassAlphaMaskDrawFunction.intern(),
                mask.read().id::<DrawMaterial>(),
            ),
            (
                MainPassTransmissiveDrawFunction.intern(),
                transmissive.read().id::<DrawMaterial>(),
            ),
            (
                MainPassTransparentDrawFunction.intern(),
                transparent.read().id::<DrawMaterial>(),
            ),
            (
                PrepassOpaqueDrawFunction.intern(),
                pre_opaque.read().id::<DrawPrepass>(),
            ),
            (
                PrepassAlphaMaskDrawFunction.intern(),
                pre_mask.read().id::<DrawPrepass>(),
            ),
            (
                PrepassOpaqueDepthOnlyDrawFunction.intern(),
                pre_opaque.read().id::<DrawDepthOnlyPrepass>(),
            ),
            (
                DeferredOpaqueDrawFunction.intern(),
                def_opaque.read().id::<DrawPrepass>(),
            ),
            (
                DeferredAlphaMaskDrawFunction.intern(),
                def_mask.read().id::<DrawPrepass>(),
            ),
            (
                ShadowsDrawFunction.intern(),
                shadow.read().id::<DrawPrepass>(),
            ),
            (
                ShadowsDepthOnlyDrawFunction.intern(),
                shadow.read().id::<DrawDepthOnlyPrepass>(),
            ),
        ];

        let render_method = match desc.opaque_render_method {
            OpaqueRendererMethod::Forward => OpaqueRendererMethod::Forward,
            OpaqueRendererMethod::Deferred => OpaqueRendererMethod::Deferred,
            // O campo do `DefaultOpaqueRendererMethod` é privado; o valor sai pela reflection.
            OpaqueRendererMethod::Auto => {
                bevy::reflect::tuple_struct::TupleStruct::field(&**default_method, 0)
                    .and_then(|f| f.try_downcast_ref::<OpaqueRendererMethod>())
                    .copied()
                    .unwrap_or(OpaqueRendererMethod::Forward)
            }
        };
        let render_phase_type = match desc.alpha_mode {
            _ if desc.reads_view_transmission_texture => RenderPhaseType::Transmissive,
            AlphaMode::Blend | AlphaMode::Premultiplied | AlphaMode::Add | AlphaMode::Multiply => {
                RenderPhaseType::Transparent
            }
            AlphaMode::Opaque | AlphaMode::AlphaToCoverage => RenderPhaseType::Opaque,
            AlphaMode::Mask(_) => RenderPhaseType::AlphaMask,
        };

        let mut properties = MaterialProperties {
            alpha_mode: desc.alpha_mode,
            depth_bias: desc.depth_bias,
            reads_view_transmission_texture: desc.reads_view_transmission_texture,
            render_phase_type,
            render_method,
            mesh_pipeline_key_bits: ErasedMeshPipelineKey::new(MeshPipelineKey::empty()),
            material_layout: Some(layout),
            draw_functions: draw_functions.into_iter().collect(),
            shaders: Default::default(),
            bindless: false,
            base_specialize: Some(base_specialize),
            prepass_specialize: Some(prepass_specialize),
            user_specialize: Some(user_specialize::<T>),
            material_key: ErasedMaterialKey::new(desc.key),
            shadows_enabled: desc.shadows,
            prepass_enabled: desc.prepass,
            oit_enabled: desc.oit,
        };
        // Os mesmos seis shaders que o `Material` do tipado devolve.
        properties.add_shader(MaterialVertexShader, desc.vertex_shader.clone());
        properties.add_shader(MaterialFragmentShader, desc.fragment_shader.clone());
        properties.add_shader(PrepassVertexShader, desc.vertex_shader.clone());
        properties.add_shader(PrepassFragmentShader, desc.prepass_fragment_shader);
        properties.add_shader(DeferredVertexShader, desc.vertex_shader);
        properties.add_shader(
            bevy::pbr::DeferredFragmentShader,
            desc.fragment_shader.clone(),
        );
        Ok(PreparedMaterial {
            binding,
            properties: Arc::new(properties),
        })
    }

    fn unload_asset(
        source_asset: AssetId<Self::SourceAsset>,
        (_, _, _, _, _, allocators, bindings, _): &mut SystemParamItem<Self::Param>,
    ) {
        if let Some(id) = bindings.remove(&source_asset.untyped())
            && let Some(allocator) = allocators.get_mut(&TypeId::of::<T>())
        {
            allocator.free(id);
        }
    }
}

/// Entidades a re-especializar (o `EntitiesNeedingSpecialization<M>` do Bevy, para o componente
/// `C`).
#[derive(Resource)]
struct NeedsSpecialization<C> {
    changed: Vec<Entity>,
    removed: Vec<Entity>,
    _m: PhantomData<C>,
}

impl<C> Default for NeedsSpecialization<C> {
    fn default() -> Self {
        Self {
            changed: Vec::new(),
            removed: Vec::new(),
            _m: PhantomData,
        }
    }
}

/// Plugin do caminho apagado para o asset `T`, desenhado pelas entidades com `Mesh3d` + `C`.
/// O asset `T` tem de estar registrado (`init_asset`).
pub struct ErasedSurfacePlugin<T, C>(PhantomData<(T, C)>);

impl<T, C> Default for ErasedSurfacePlugin<T, C> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T, C> Plugin for ErasedSurfacePlugin<T, C>
where
    T: ErasedSurfaceSource,
    C: Component + AsAssetId<Asset = T>,
{
    fn build(&self, app: &mut App) {
        app.add_plugins(ErasedRenderAssetPlugin::<ErasedSurface<T>>::default())
            .init_resource::<NeedsSpecialization<C>>()
            .add_systems(
                PostUpdate,
                (
                    mark_meshes_changed::<C>,
                    check_needs_specialization::<C>.after(AssetEventSystems),
                )
                    .after(bevy::mesh::mark_3d_meshes_as_changed_if_their_assets_changed),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, add_allocator::<T>)
            .add_systems(
                ExtractSchedule,
                (
                    extract_instances::<C>.in_set(MaterialExtractionSystems),
                    early_sweep::<C>
                        .after(MaterialExtractionSystems)
                        .before(late_sweep_material_instances),
                    extract_changed::<C>.in_set(DirtySpecializationSystems::CheckForChanges),
                    extract_removed::<C>.in_set(DirtySpecializationSystems::CheckForRemovals),
                ),
            );
    }
}

fn add_allocator<T: ErasedSurfaceSource>(
    device: Res<RenderDevice>,
    mut allocators: ResMut<MaterialBindGroupAllocators>,
) {
    // Não-bindless: o layout de cada alocação é o do asset (`allocate_unprepared`); o passado
    // aqui só existe na assinatura.
    allocators.insert(
        TypeId::of::<T>(),
        MaterialBindGroupAllocator::new(
            &device,
            T::ALLOCATOR_LABEL,
            None,
            BindGroupLayoutDescriptor::new(T::ALLOCATOR_LABEL, &[]),
            None,
        ),
    );
}

#[allow(clippy::type_complexity)]
fn mark_meshes_changed<C: Component + AsAssetId>(
    mut q: Query<&mut Mesh3d, Or<(Changed<C>, AssetChanged<C>)>>,
) {
    for mut m in &mut q {
        m.set_changed();
    }
}

#[allow(clippy::type_complexity)]
fn check_needs_specialization<C: Component + AsAssetId>(
    q: Query<
        Entity,
        (
            Or<(
                Changed<Mesh3d>,
                AssetChanged<Mesh3d>,
                Changed<C>,
                AssetChanged<C>,
            )>,
            With<C>,
        ),
    >,
    mut par: Local<Parallel<Vec<Entity>>>,
    mut needs: ResMut<NeedsSpecialization<C>>,
    mut removed_mesh: RemovedComponents<Mesh3d>,
    mut removed_mat: RemovedComponents<C>,
) {
    needs.changed.clear();
    needs.removed.clear();
    q.par_iter().for_each(|e| par.borrow_local_mut().push(e));
    par.drain_into(&mut needs.changed);
    for e in removed_mesh.read().chain(removed_mat.read()) {
        needs.removed.push(e);
    }
}

#[allow(clippy::type_complexity)]
fn extract_instances<C: Component + AsAssetId>(
    mut instances: ResMut<RenderMaterialInstances>,
    q: Extract<Query<(Entity, &ViewVisibility, &C), Or<(Changed<ViewVisibility>, Changed<C>)>>>,
) {
    let tick = instances.current_change_tick;
    for (entity, vis, c) in &q {
        if vis.get() {
            instances.instances.insert(
                entity.into(),
                RenderMaterialInstance {
                    asset_id: c.as_asset_id().untyped(),
                    last_change_tick: tick,
                },
            );
        } else {
            instances.instances.remove(&MainEntity::from(entity));
        }
    }
}

fn early_sweep<C: Component>(
    mut instances: ResMut<RenderMaterialInstances>,
    mut removed: Extract<RemovedComponents<C>>,
) {
    let tick = instances.current_change_tick;
    for entity in removed.read() {
        if let Entry::Occupied(e) = instances.instances.entry(entity.into())
            && e.get().last_change_tick != tick
        {
            e.remove();
        }
    }
}

fn extract_changed<C: Component>(
    needs: Extract<Res<NeedsSpecialization<C>>>,
    mut dirty: ResMut<DirtySpecializations>,
) {
    for e in &needs.changed {
        dirty.changed_renderables.insert(MainEntity::from(*e));
    }
}

fn extract_removed<C: Component>(
    needs: Extract<Res<NeedsSpecialization<C>>>,
    mut dirty: ResMut<DirtySpecializations>,
) {
    for e in &needs.removed {
        dirty.removed_renderables.insert(MainEntity::from(*e));
    }
}
