//! Type-erased material with a **per-asset** layout (`docs/phase-4-design.md` §2.4, spike P4a):
//! the backend of `prism_asset`'s `DynamicSurfaceMaterial`, following the same path as Bevy
//! 0.20.1's `shader_advanced/manual_material.rs` example (no `impl Material`).
//!
//! `prism_asset` describes each asset ([`ErasedSurfaceSource::describe`]: exact layout,
//! resources, shaders, render state and key) and the specialization
//! ([`ErasedSurfaceSource::specialize`]); this crate builds the `PreparedMaterial` with per-asset
//! `MaterialProperties`, like the `prepare_asset` of `MaterialPlugin<M>`
//! (`bevy_pbr/material.rs:1673-1790`): the 11 draw functions (main, prepass, deferred and
//! shadow), Bevy's `base_specialize` and a `prepass_specialize` identical to Bevy's private one
//! (`bevy_pbr/material.rs:1565-1590`). The extraction into `RenderMaterialInstances` and the
//! dirty specializations follow `extract_mesh_materials`/`check_entities_needing_specialization`.
//!
//! Fragile to Bevy changes (Phase 4 R2): that is why the `dynamic_*` tests compare the dynamic
//! material with the typed one (golden `Exact`) in every pass.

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
    MaterialBindGroupAllocator, MaterialBindGroupAllocators, MaterialBindingId,
    RenderMaterialBindings,
};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::DrawFunctions;
use bevy::render::render_resource::{
    BindGroupBuilder, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType,
    BufferBindingType, BufferInitDescriptor, BufferUsages, CachedRenderPipelineId, PipelineCache,
    RenderPipelineDescriptor, SamplerBindingType, ShaderStages, SpecializedMeshPipelineError,
    SpecializedMeshPipelines, StorageTextureAccess, TextureFormat, TextureSampleType,
    TextureViewDimension, UnpreparedBindingResource, UnpreparedBindingResources,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{FallbackImage, GpuImage};
use bevy::render::{Extract, ExtractSchedule, RenderApp, RenderStartup};
use bevy::utils::Parallel;

pub use bevy::material::{AlphaMode, OpaqueRendererMethod};

/// Dimension of a material texture (`#[texture(dim = ..)]`).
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

    /// WGSL name of the dimension (`2d`, `cube`, `3d`, `2d_array`).
    pub fn wgsl(self) -> &'static str {
        match self {
            Self::D2 => "2d",
            Self::Cube => "cube",
            Self::D3 => "3d",
            Self::D2Array => "2d_array",
        }
    }

    /// Inverse of [`Self::wgsl`].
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

/// A binding in the material group of a type-erased asset.
#[derive(Clone, Debug, PartialEq)]
pub enum ErasedBinding {
    /// `var<uniform>` with the bytes already in WGSL layout.
    Uniform {
        /// `@binding`.
        binding: u32,
        /// Uniform bytes (`uniform` layout).
        bytes: Vec<u8>,
    },
    /// Sampled texture (`binding`) + the image's sampler (`binding + 1`), like `AsBindGroup`'s
    /// `#[texture(N)] #[sampler(N + 1)]`. `None` → `FallbackImage`.
    Texture {
        /// `@binding` of the texture (the sampler goes at `binding + 1`).
        binding: u32,
        /// Dimension.
        dim: SurfaceTextureDim,
        /// Image (`None` → fallback).
        image: Option<AssetId<Image>>,
    },
    /// `var<storage, read_write>` in the fragment stage only (the Phase 4 debug buffer, §4.1).
    FragmentStorage {
        /// `@binding`.
        binding: u32,
        /// The buffer (must be on the GPU; otherwise prepare retries next frame).
        buffer: AssetId<ShaderBuffer>,
    },
    /// `var<storage, read>` in the vertex and fragment stages: the `#[instance]` array (binding
    /// 100) and the `globals(..)` buffers (110..), like `#[storage(N, read_only)]`.
    Storage {
        /// `@binding`.
        binding: u32,
        /// The buffer (must be on the GPU; otherwise prepare retries next frame).
        buffer: AssetId<ShaderBuffer>,
    },
    /// `texture_storage_<dim><format, read>` in the vertex and fragment stages (a texture a
    /// kernel writes, read with `textureLoad`; no sampler), like
    /// `#[storage_texture(N, access = ReadOnly)]`.
    StorageTexture {
        /// `@binding`.
        binding: u32,
        /// Texel format (the WGSL format of the declaration).
        format: TextureFormat,
        /// Dimension (`D2` or `D3`).
        dim: SurfaceTextureDim,
        /// The image (must be on the GPU; otherwise prepare retries next frame).
        image: Option<AssetId<Image>>,
    },
}

/// The texel format of a WGSL storage texture format name (`rgba8unorm`, `r32float`, ..): the
/// formats a material can read as a read-only storage texture.
pub fn storage_texture_format(wgsl: &str) -> Option<TextureFormat> {
    use TextureFormat as F;
    Some(match wgsl {
        "rgba8unorm" => F::Rgba8Unorm,
        "rgba8snorm" => F::Rgba8Snorm,
        "rgba8uint" => F::Rgba8Uint,
        "rgba8sint" => F::Rgba8Sint,
        "rgba16uint" => F::Rgba16Uint,
        "rgba16sint" => F::Rgba16Sint,
        "rgba16float" => F::Rgba16Float,
        "r32uint" => F::R32Uint,
        "r32sint" => F::R32Sint,
        "r32float" => F::R32Float,
        "rg32uint" => F::Rg32Uint,
        "rg32sint" => F::Rg32Sint,
        "rg32float" => F::Rg32Float,
        "rgba32uint" => F::Rgba32Uint,
        "rgba32sint" => F::Rgba32Sint,
        "rgba32float" => F::Rgba32Float,
        "bgra8unorm" => F::Bgra8Unorm,
        _ => return None,
    })
}

/// Exact material group layout for `bindings` (same visibilities and types that
/// `#[derive(AsBindGroup)]` generates for `#[uniform]`, `#[texture]` and `#[sampler]`).
pub fn layout_for(label: &str, bindings: &[ErasedBinding]) -> BindGroupLayoutDescriptor {
    let mut entries = Vec::new();
    for b in bindings {
        match b {
            ErasedBinding::Uniform { binding, .. } => entries.push(BindGroupLayoutEntry {
                binding: *binding,
                visibility: ShaderStages::FRAGMENT | ShaderStages::VERTEX | ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    // No minimum: when a layout changes (an edit of a shader graph's properties)
                    // the generated module is replaced in place and Bevy re-queues the pipelines of
                    // the old definition, still under their old layout. With the old size as a
                    // minimum that recompile fails wgpu validation (the new struct is larger) and
                    // takes the app down; without it the old pipeline compiles, nothing draws
                    // with it, and the bound buffer is checked at draw time instead.
                    min_binding_size: None,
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
            ErasedBinding::Storage { binding, .. } => entries.push(BindGroupLayoutEntry {
                binding: *binding,
                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
            ErasedBinding::StorageTexture {
                binding,
                format,
                dim,
                ..
            } => entries.push(BindGroupLayoutEntry {
                binding: *binding,
                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                ty: BindingType::StorageTexture {
                    access: StorageTextureAccess::ReadOnly,
                    format: *format,
                    view_dimension: dim.view(),
                },
                count: None,
            }),
        }
    }
    BindGroupLayoutDescriptor::new(label.to_string(), &entries)
}

/// Description of a type-erased asset ([`ErasedSurfaceSource::describe`]).
#[derive(Clone, Debug)]
pub struct ErasedSurfaceDesc<K> {
    /// Layout label (`<name>_material`).
    pub label: String,
    /// Bindings, in layout order.
    pub bindings: Vec<ErasedBinding>,
    /// `AlphaMode` of this instance.
    pub alpha_mode: AlphaMode,
    /// Path for opaque objects (`Auto` → `DefaultOpaqueRendererMethod`).
    pub opaque_render_method: OpaqueRendererMethod,
    /// `Material::depth_bias` (transparent sort order).
    pub depth_bias: f32,
    /// Reads the `ViewTransmissionTexture` (`Transmissive3d` phase).
    pub reads_view_transmission_texture: bool,
    /// `Material::enable_prepass`.
    pub prepass: bool,
    /// `Material::enable_shadows`.
    pub shadows: bool,
    /// `Material::enable_oit`.
    pub oit: bool,
    /// Vertex shader (main, prepass, deferred and shadows).
    pub vertex_shader: Handle<Shader>,
    /// Fragment shader of the main pass and the G-buffer.
    pub fragment_shader: Handle<Shader>,
    /// Fragment shader of the prepass and shadows.
    pub prepass_fragment_shader: Handle<Shader>,
    /// Pipeline key (goes into the `ErasedMaterialKey`; include the definition id).
    pub key: K,
}

/// An asset type drawn through the type-erased path. Implemented by `prism_asset`.
pub trait ErasedSurfaceSource: Asset + Clone {
    /// Pipeline key.
    type Key: Clone + Hash + PartialEq + Eq + Send + Sync + 'static;
    /// Label of the bind group allocator.
    const ALLOCATOR_LABEL: &'static str;
    /// Description of this asset (called on every `prepare_asset`).
    fn describe(&self) -> ErasedSurfaceDesc<Self::Key>;
    /// Pipeline specialization (the typed material's `Material::specialize`), in every pass.
    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        mesh_key: MeshPipelineKey,
        key: &Self::Key,
    ) -> Result<(), SpecializedMeshPipelineError>;
}

/// Marker for the `ErasedRenderAsset` (the orphan rule prevents implementing it directly on the
/// user's type, like Bevy's `MeshMaterial3d<M>`).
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

/// Identical to the private `prepass_specialize` of `bevy_pbr` 0.20.1 (`material.rs:1565-1590`).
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

/// Builds the material bind group of one type-erased asset in the type's allocator (what
/// `AsBindGroup`'s `build_bind_group` would do) and returns where it is stored. A texture or
/// buffer that is not on the GPU yet is `RetryNextUpdate(source)`. Shared with the 2D path
/// ([`crate::dynamic_material2d`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn allocate_bindings<T: Asset>(
    source: T,
    asset_id: AssetId<T>,
    bindings_desc: &[ErasedBinding],
    layout: &BindGroupLayoutDescriptor,
    device: &RenderDevice,
    images: &RenderAssets<GpuImage>,
    shader_buffers: &RenderAssets<GpuShaderBuffer>,
    fallback: &FallbackImage,
    allocators: &mut MaterialBindGroupAllocators,
    render_bindings: &mut RenderMaterialBindings,
) -> Result<MaterialBindingId, PrepareAssetError<T>> {
    // Resources (what `AsBindGroup`'s `build_bind_group` would do).
    let mut resources = Vec::new();
    for b in bindings_desc {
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
            ErasedBinding::FragmentStorage { binding, buffer }
            | ErasedBinding::Storage { binding, buffer } => {
                let Some(b) = shader_buffers.get(*buffer) else {
                    return Err(PrepareAssetError::RetryNextUpdate(source));
                };
                resources.push((
                    *binding,
                    UnpreparedBindingResource::Buffer(b.buffer.clone()),
                ));
            }
            ErasedBinding::StorageTexture {
                binding,
                dim,
                image,
                ..
            } => {
                let Some(img) = image.and_then(|id| images.get(id)) else {
                    return Err(PrepareAssetError::RetryNextUpdate(source));
                };
                resources.push((
                    *binding,
                    UnpreparedBindingResource::TextureView(dim.view(), img.texture_view.clone()),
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
    let binding = match render_bindings.entry(asset_id.into()) {
        Entry::Occupied(mut e) => {
            allocator.free(*e.get());
            let new = allocator.allocate_unprepared(&mut unprepared, layout);
            *e.get_mut() = new;
            new
        }
        Entry::Vacant(e) => *e.insert(allocator.allocate_unprepared(&mut unprepared, layout)),
    };
    Ok(binding)
}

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
        let binding = allocate_bindings(
            source,
            asset_id,
            &desc.bindings,
            &layout,
            device,
            images,
            shader_buffers,
            fallback,
            allocators,
            bindings,
        )?;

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
            // The `DefaultOpaqueRendererMethod` field is private; the value comes out through reflection.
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
        // The same six shaders the typed `Material` returns.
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

/// Entities to re-specialize (Bevy's `EntitiesNeedingSpecialization<M>`, for component `C`).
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

/// Type-erased path plugin for asset `T`, drawn by entities with `Mesh3d` + `C`.
/// Asset `T` must be registered (`init_asset`).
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
    // Non-bindless: each allocation's layout is the asset's (`allocate_unprepared`); the one
    // passed here only exists to satisfy the signature.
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
