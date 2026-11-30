//! Type-erased 2D material with a **per-asset** layout (`2d` feature, prism-0cz.43): the backend
//! of `prism_asset`'s `DynamicSurfaceMaterial2d`, the `Mesh2d` counterpart of
//! [`crate::dynamic_material`].
//!
//! `prism_asset` describes each asset ([`ErasedSurface2dSource::describe`]: exact layout,
//! resources, shaders, alpha mode and key) and the specialization
//! ([`ErasedSurface2dSource::specialize`]); this crate builds the `PreparedMaterial2d` with
//! per-asset `MaterialProperties`, like the `prepare_asset` of `Material2dPlugin<M>`
//! (`bevy_sprite_render/mesh2d/material.rs:1237-1325`): the three draw functions (opaque, alpha
//! mask, transparent), Bevy's `base_specialize` and a `user_specialize` that calls back into the
//! asset type. The extraction into `RenderMaterial2dInstances` and the dirty specializations
//! follow `extract_mesh_materials_2d`/`check_entities_needing_specialization`.
//!
//! `Materials2dPlugin` (the specialize/queue systems and the draw commands) is Bevy's and is
//! shared with every typed 2D material; only the per-type parts of `Material2dPlugin<M>` are
//! reimplemented here. Fragile to Bevy changes: the `dynamic_2d_*` tests compare the dynamic
//! material with the typed one (golden `Exact`).

use std::any::{Any, TypeId};
use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::prelude::AssetChanged;
use bevy::asset::{AsAssetId, AssetEventSystems};
use bevy::camera::visibility::ViewVisibility;
use bevy::core_pipeline::core_2d::{AlphaMask2d, Opaque2d, Transparent2d};
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::{SRes, SResMut};
use bevy::material::key::{ErasedMaterialKey, ErasedMaterialPipelineKey, ErasedMeshPipelineKey};
use bevy::material::labels::DrawFunctionLabel;
use bevy::material::{MaterialProperties, RenderPhaseType};
use bevy::mesh::{Mesh2d, MeshVertexBufferLayoutRef};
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
use bevy::render::render_phase::SetItemPipeline;
use bevy::render::render_resource::{
    BindGroupLayoutDescriptor, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{FallbackImage, GpuImage};
use bevy::render::{Extract, ExtractSchedule, RenderApp, RenderStartup};
use bevy::sprite_render::{
    DrawMesh2d, Material2dFragmentShader, Material2dVertexShader, Mesh2dPipelineKey,
    Pass2dAlphaMaskDrawFunction, Pass2dOpaqueDrawFunction, Pass2dTransparentDrawFunction,
    PreparedMaterial2d, RenderMaterial2dInstances, SetMaterial2dBindGroup, SetMesh2dBindGroup,
    SetMesh2dViewBindGroup, alpha_mode_pipeline_key_2d, base_specialize, extract_2d_meshes,
};
use bevy::utils::Parallel;

use crate::dynamic_material::{ErasedBinding, allocate_bindings, layout_for};

pub use bevy::sprite_render::AlphaMode2d;

/// Description of a type-erased 2D asset ([`ErasedSurface2dSource::describe`]).
#[derive(Clone, Debug)]
pub struct ErasedSurface2dDesc<K> {
    /// Layout label (`<name>_material2d`).
    pub label: String,
    /// Bindings, in layout order (the material group is `@group(2)`).
    pub bindings: Vec<ErasedBinding>,
    /// `AlphaMode2d` of this instance.
    pub alpha_mode: AlphaMode2d,
    /// `Material2d::depth_bias` (transparent sort order).
    pub depth_bias: f32,
    /// Vertex shader.
    pub vertex_shader: Handle<Shader>,
    /// Fragment shader.
    pub fragment_shader: Handle<Shader>,
    /// Pipeline key (goes into the `ErasedMaterialKey`; include the definition id).
    pub key: K,
}

/// An asset type drawn through the type-erased 2D path. Implemented by `prism_asset`.
pub trait ErasedSurface2dSource: Asset + Clone {
    /// Pipeline key.
    type Key: Clone + Hash + PartialEq + Eq + Send + Sync + 'static;
    /// Label of the bind group allocator.
    const ALLOCATOR_LABEL: &'static str;
    /// Description of this asset (called on every `prepare_asset`).
    fn describe(&self) -> ErasedSurface2dDesc<Self::Key>;
    /// Pipeline specialization (the typed material's `Material2d::specialize`).
    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        mesh_key: Mesh2dPipelineKey,
        key: &Self::Key,
    ) -> Result<(), SpecializedMeshPipelineError>;
}

/// Marker for the `ErasedRenderAsset` (the orphan rule prevents implementing it directly on the
/// user's type, like Bevy's `MeshMaterial2d<M>`).
pub struct ErasedSurface2d<T>(PhantomData<T>);

fn user_specialize<T: ErasedSurface2dSource>(
    _pipeline: &dyn Any,
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    key: ErasedMaterialPipelineKey,
) -> Result<(), SpecializedMeshPipelineError> {
    let k: T::Key = key.material_key.to_key();
    T::specialize(descriptor, layout, key.mesh_key.downcast(), &k)
}

/// The same command tuple as `bevy_sprite_render`'s private `DrawMaterial2d` (its `TypeId`
/// finds the registered draw function).
type DrawMaterial2d = (
    SetItemPipeline,
    SetMesh2dViewBindGroup<0>,
    SetMesh2dBindGroup<1>,
    SetMaterial2dBindGroup<2>,
    DrawMesh2d,
);

impl<T: ErasedSurface2dSource> ErasedRenderAsset for ErasedSurface2d<T> {
    type SourceAsset = T;
    type ErasedAsset = PreparedMaterial2d;
    type Param = (
        SRes<RenderDevice>,
        SRes<RenderAssets<GpuImage>>,
        SRes<RenderAssets<GpuShaderBuffer>>,
        SRes<FallbackImage>,
        SResMut<MaterialBindGroupAllocators>,
        SResMut<RenderMaterialBindings>,
        SRes<DrawFunctions<Opaque2d>>,
        SRes<DrawFunctions<AlphaMask2d>>,
        SRes<DrawFunctions<Transparent2d>>,
    );

    fn prepare_asset(
        source: Self::SourceAsset,
        asset_id: AssetId<Self::SourceAsset>,
        (
            device,
            images,
            shader_buffers,
            fallback,
            allocators,
            bindings,
            opaque_draw,
            alpha_mask_draw,
            transparent_draw,
        ): &mut SystemParamItem<Self::Param>,
    ) -> Result<Self::ErasedAsset, PrepareAssetError<Self::SourceAsset>> {
        let desc = source.describe();
        let layout: BindGroupLayoutDescriptor = layout_for(&desc.label, &desc.bindings);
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

        let alpha_mode = AlphaMode::from(desc.alpha_mode);
        let mut mesh_pipeline_key_bits = Mesh2dPipelineKey::empty();
        mesh_pipeline_key_bits.insert(alpha_mode_pipeline_key_2d(alpha_mode));
        let render_phase_type = match desc.alpha_mode {
            AlphaMode2d::Opaque => RenderPhaseType::Opaque,
            AlphaMode2d::Mask(_) => RenderPhaseType::AlphaMask,
            AlphaMode2d::Blend => RenderPhaseType::Transparent,
        };
        let draw_functions = [
            (
                Pass2dOpaqueDrawFunction.intern(),
                opaque_draw.read().id::<DrawMaterial2d>(),
            ),
            (
                Pass2dAlphaMaskDrawFunction.intern(),
                alpha_mask_draw.read().id::<DrawMaterial2d>(),
            ),
            (
                Pass2dTransparentDrawFunction.intern(),
                transparent_draw.read().id::<DrawMaterial2d>(),
            ),
        ];
        let mut properties = MaterialProperties {
            alpha_mode,
            depth_bias: desc.depth_bias,
            reads_view_transmission_texture: false,
            render_phase_type,
            render_method: bevy::material::OpaqueRendererMethod::Forward,
            mesh_pipeline_key_bits: ErasedMeshPipelineKey::new(mesh_pipeline_key_bits),
            material_layout: Some(layout),
            draw_functions: draw_functions.into_iter().collect(),
            shaders: Default::default(),
            bindless: false,
            base_specialize: Some(base_specialize),
            prepass_specialize: None,
            user_specialize: Some(user_specialize::<T>),
            material_key: ErasedMaterialKey::new(desc.key),
            shadows_enabled: false,
            prepass_enabled: false,
            oit_enabled: false,
        };
        properties.add_shader(Material2dVertexShader, desc.vertex_shader);
        properties.add_shader(Material2dFragmentShader, desc.fragment_shader);
        Ok(PreparedMaterial2d {
            binding,
            properties: Arc::new(properties),
        })
    }

    fn unload_asset(
        source_asset: AssetId<Self::SourceAsset>,
        (_, _, _, _, allocators, bindings, ..): &mut SystemParamItem<Self::Param>,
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

/// Type-erased 2D path plugin for asset `T`, drawn by entities with `Mesh2d` + `C`. Asset `T`
/// must be registered (`init_asset`) and Bevy's 2D render plugins (`Materials2dPlugin`) present.
pub struct ErasedSurface2dPlugin<T, C>(PhantomData<(T, C)>);

impl<T, C> Default for ErasedSurface2dPlugin<T, C> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T, C> Plugin for ErasedSurface2dPlugin<T, C>
where
    T: ErasedSurface2dSource,
    C: Component + AsAssetId<Asset = T>,
{
    fn build(&self, app: &mut App) {
        app.add_plugins(ErasedRenderAssetPlugin::<ErasedSurface2d<T>>::default())
            .init_resource::<NeedsSpecialization<C>>()
            .add_systems(
                PostUpdate,
                (
                    mark_meshes_changed::<C>,
                    check_needs_specialization::<C>.after(AssetEventSystems),
                )
                    .chain(),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, add_allocator::<T>)
            .add_systems(
                ExtractSchedule,
                (
                    extract_instances::<C>.before(extract_2d_meshes),
                    extract_changed::<C>.in_set(DirtySpecializationSystems::CheckForChanges),
                    extract_removed::<C>.in_set(DirtySpecializationSystems::CheckForRemovals),
                ),
            );
    }
}

fn add_allocator<T: ErasedSurface2dSource>(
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
    mut q: Query<&mut Mesh2d, Or<(Changed<C>, AssetChanged<C>)>>,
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
                Changed<Mesh2d>,
                AssetChanged<Mesh2d>,
                Changed<C>,
                AssetChanged<C>,
            )>,
            With<C>,
        ),
    >,
    mut par: Local<Parallel<Vec<Entity>>>,
    mut needs: ResMut<NeedsSpecialization<C>>,
    mut removed_mesh: RemovedComponents<Mesh2d>,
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
    mut instances: ResMut<RenderMaterial2dInstances>,
    changed: Extract<
        Query<(Entity, &ViewVisibility, &C), Or<(Changed<ViewVisibility>, Changed<C>)>>,
    >,
    mut removed: Extract<RemovedComponents<C>>,
) {
    for (entity, vis, c) in &changed {
        if vis.get() {
            instances.insert(entity.into(), c.as_asset_id().untyped());
        } else if instances
            .get(&MainEntity::from(entity))
            .is_some_and(|id| id.type_id() == TypeId::of::<C::Asset>())
        {
            instances.remove(&MainEntity::from(entity));
        }
    }
    for entity in removed.read() {
        // Only the entries of this asset type (another type may have taken the entity over in
        // the same frame), and not an entity that came back changed above.
        if !changed.contains(entity)
            && let Entry::Occupied(e) = instances.entry(entity.into())
            && e.get().type_id() == TypeId::of::<C::Asset>()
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
