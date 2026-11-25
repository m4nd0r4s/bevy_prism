//! Caminho instanciado próprio do Prism para surface materials (`GpuInstances` + material;
//! `docs/fase-3-design.md` §3.8, prism-aov.21).
//!
//! O pipeline de mesh do Bevy 0.20.1 não serve para desenhar N instâncias de um buffer do
//! usuário: o `@builtin(instance_index)` indexa o `mesh[]` (`MeshUniform`) de outras entidades
//! e o WGSL não tem `first_instance`. Este módulo monta um pipeline que **reaproveita** o do
//! Bevy:
//!
//! - o descriptor sai do `MeshPipeline::specialize` + os passos do `MaterialPipelineSpecializer`
//!   (def `MATERIAL_BIND_GROUP`, layout do material no grupo 3, OIT, bindless) + o `specialize`
//!   do material (o gerado pelo `#[derive(SurfaceMaterial)]`), com os shaders **instanciados**
//!   do material (gerados com `PRISM_GPU_INSTANCES`);
//! - o grupo 2 tem o **mesmo layout** do Bevy (`mesh_layouts.model_only`: `mesh[]` no binding 0
//!   e os metadados de compressão no 9), mas o Prism liga um `mesh[]` próprio com **um**
//!   `MeshUniform` (o transform da entidade). O template lê sempre `mesh[0]` e passa o
//!   `instance_index` do desenho ao usuário (`VertexInput`/`SurfaceInput.instance_index`);
//! - grupos 0 e 1 (view) e 3 (material) são os do Bevy, achados pelo id do asset do material
//!   ([`material_bind_group`]), sem `MeshMaterial3d` na entidade (senão o Bevy também a
//!   desenharia).
//!
//! Só main pass (forward); o desenho entra numa fase ordenada (`Transparent3d`). Sem prepass e
//! sem sombras (prism-aov.22). Meshes com morph targets ou skinning não são suportadas.

use std::sync::Arc;

use bevy::asset::UntypedAssetId;
use bevy::ecs::system::SystemParam;
use bevy::material::MaterialProperties;
use bevy::material::key::{ErasedMaterialPipelineKey, ErasedMeshPipelineKey};
use bevy::math::Affine3;
use bevy::mesh::BaseMeshPipelineKey;
use bevy::pbr::{
    MATERIAL_BIND_GROUP_INDEX, MaterialPipeline, MeshFlags, MeshPipeline, MeshPipelineKey,
    MeshTransforms, MeshUniform, PreparedMaterial, ViewKeyCache, alpha_mode_pipeline_key,
};
use bevy::prelude::*;
use bevy::render::erased_render_asset::ErasedRenderAssets;
use bevy::render::material_bind_groups::MaterialBindGroupAllocators;
use bevy::render::mesh::allocator::MeshAllocator;
use bevy::render::mesh::{MeshMetadataFallbackBuffer, RenderMesh};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntry, BufferInitDescriptor, BufferUsages, CachedRenderPipelineId,
    PipelineCache, RenderPipelineDescriptor, SpecializedMeshPipeline, SpecializedMeshPipelineError,
    SpecializedMeshPipelines, encase,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::view::ExtractedView;
use bevy::shader::{Shader, ShaderDefVal};

pub use bevy::pbr::{SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup};
pub use bevy::render::material_bind_groups::MaterialBindGroupAllocators as MaterialAllocators;

/// Def posto nos dois estágios dos pipelines instanciados (contrato §2.3).
pub const GPU_INSTANCES_DEF: &str = "PRISM_GPU_INSTANCES";

/// Especializa o pipeline instanciado de um material (ver o [módulo](self)).
pub struct InstancedMaterialSpecializer {
    mesh_pipeline: MeshPipeline,
    properties: Arc<MaterialProperties>,
    vertex: Handle<Shader>,
    fragment: Handle<Shader>,
}

/// Chave: a do material do Bevy (inclui o tipo e o `bind_group_data`) + os shaders instanciados.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct InstancedMaterialKey {
    material: ErasedMaterialPipelineKey,
    vertex: AssetId<Shader>,
    fragment: AssetId<Shader>,
}

impl SpecializedMeshPipeline for InstancedMaterialSpecializer {
    type Key = InstancedMaterialKey;

    fn specialize(
        &self,
        key: Self::Key,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
    ) -> Result<RenderPipelineDescriptor, SpecializedMeshPipelineError> {
        let mesh_key: MeshPipelineKey = key.material.mesh_key.downcast();
        let mut descriptor = self.mesh_pipeline.specialize(mesh_key, layout)?;
        // Os passos do `MaterialPipelineSpecializer` (bevy_pbr/material.rs, 0.20.1).
        let group = ShaderDefVal::UInt(
            "MATERIAL_BIND_GROUP".into(),
            MATERIAL_BIND_GROUP_INDEX as u32,
        );
        descriptor.vertex.shader_defs.push(group.clone());
        descriptor.vertex.shader = self.vertex.clone();
        // `specialize` (abaixo) só chega aqui com o layout presente.
        let material_layout = self.properties.material_layout.clone().unwrap_or_default();
        descriptor.layout.insert(3, material_layout);
        let Some(fragment) = descriptor.fragment.as_mut() else {
            return Ok(descriptor);
        };
        fragment.shader_defs.push(group);
        fragment.shader = self.fragment.clone();
        let oit = mesh_key.contains(MeshPipelineKey::OIT_ENABLED)
            && self.properties.oit_enabled
            && matches!(
                self.properties.alpha_mode,
                AlphaMode::Blend | AlphaMode::Premultiplied | AlphaMode::Add
            );
        if oit {
            if let Some(t) = fragment.targets[0].as_mut() {
                t.blend = None;
            }
            fragment.shader_defs.push("MATERIAL_OIT_ENABLED".into());
            if let Some(ds) = descriptor.depth_stencil.as_mut() {
                ds.depth_write_enabled = Some(false);
            }
        }
        if self.properties.bindless {
            descriptor.vertex.shader_defs.push("BINDLESS".into());
            if let Some(f) = descriptor.fragment.as_mut() {
                f.shader_defs.push("BINDLESS".into());
            }
        }
        // As instâncias não estão no prepass: a normal vem do próprio fragment.
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs
                .retain(|d| d != &ShaderDefVal::from("LOAD_PREPASS_NORMALS"));
            f.shader_defs.push(GPU_INSTANCES_DEF.into());
        }
        descriptor.vertex.shader_defs.push(GPU_INSTANCES_DEF.into());
        if let Some(specialize) = self.properties.user_specialize {
            let pipeline = MaterialPipeline {
                mesh_pipeline: self.mesh_pipeline.clone(),
            };
            specialize(&pipeline, &mut descriptor, layout, key.material)?;
        }
        descriptor.label = Some("prism_instanced_material_pipeline".into());
        Ok(descriptor)
    }
}

/// Erro de especialização do caminho instanciado (mesh não suportada ou pipeline do Bevy).
#[derive(Debug)]
pub enum InstancedSpecializeError {
    /// A mesh tem morph targets (não suportado no caminho instanciado).
    MorphTargets,
    /// Erro do `specialize` do Bevy ou do material.
    Pipeline(SpecializedMeshPipelineError),
}

impl std::fmt::Display for InstancedSpecializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MorphTargets => write!(
                f,
                "meshes com morph targets não são suportadas pelo caminho instanciado"
            ),
            Self::Pipeline(e) => write!(f, "{e}"),
        }
    }
}

/// O que o `queue` do caminho instanciado precisa do render world do Bevy.
#[derive(SystemParam)]
pub struct InstancedMaterialPipelines<'w> {
    mesh_pipeline: Option<Res<'w, MeshPipeline>>,
    materials: Option<Res<'w, ErasedRenderAssets<PreparedMaterial>>>,
    view_keys: Option<Res<'w, ViewKeyCache>>,
    pipelines: ResMut<'w, SpecializedMeshPipelines<InstancedMaterialSpecializer>>,
    cache: Res<'w, PipelineCache>,
}

/// Pipeline especializado de um desenho instanciado.
#[derive(Clone, Copy, Debug)]
pub struct InstancedPipeline {
    /// O pipeline (no `PipelineCache`).
    pub id: CachedRenderPipelineId,
    /// `Material::depth_bias` (ordem dos transparentes).
    pub depth_bias: f32,
}

impl InstancedMaterialPipelines<'_> {
    /// Pipeline do material `material` (id do asset) com a mesh `mesh`, para a `view`, com os
    /// shaders instanciados `vertex`/`fragment`. `Ok(None)`: o material ainda não foi preparado
    /// (asset carregando) ou a view não tem chave.
    pub fn specialize(
        &mut self,
        view: &ExtractedView,
        material: UntypedAssetId,
        mesh: &RenderMesh,
        vertex: &Handle<Shader>,
        fragment: &Handle<Shader>,
    ) -> Result<Option<InstancedPipeline>, InstancedSpecializeError> {
        let (Some(mesh_pipeline), Some(materials), Some(view_keys)) = (
            self.mesh_pipeline.as_ref(),
            self.materials.as_ref(),
            self.view_keys.as_ref(),
        ) else {
            return Ok(None);
        };
        let Some(view_key) = view_keys.get(&view.retained_view_entity) else {
            return Ok(None);
        };
        let Some(prepared) = materials.get(material) else {
            return Ok(None);
        };
        if mesh.key_bits.contains(BaseMeshPipelineKey::MORPH_TARGETS) {
            return Err(InstancedSpecializeError::MorphTargets);
        }
        let props = &prepared.properties;
        if props.material_layout.is_none() {
            return Ok(None);
        }
        let mut material_bits: MeshPipelineKey = props.mesh_pipeline_key_bits.downcast();
        material_bits.insert(alpha_mode_pipeline_key(
            props.alpha_mode,
            &Msaa::from_samples(view_key.msaa_samples()),
        ));
        let mesh_key =
            *view_key | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits()) | material_bits;
        let key = InstancedMaterialKey {
            material: ErasedMaterialPipelineKey {
                type_id: material.type_id(),
                mesh_key: ErasedMeshPipelineKey::new(mesh_key),
                material_key: props.material_key.clone(),
            },
            vertex: vertex.id(),
            fragment: fragment.id(),
        };
        let specializer = InstancedMaterialSpecializer {
            mesh_pipeline: (**mesh_pipeline).clone(),
            properties: props.clone(),
            vertex: vertex.clone(),
            fragment: fragment.clone(),
        };
        let id = self
            .pipelines
            .specialize(&self.cache, &specializer, key, &mesh.layout)
            .map_err(InstancedSpecializeError::Pipeline)?;
        Ok(Some(InstancedPipeline {
            id,
            depth_bias: props.depth_bias,
        }))
    }
}

/// Registra no render world os recursos do caminho instanciado.
pub fn init_instanced_material(render_app: &mut SubApp) {
    render_app.init_resource::<SpecializedMeshPipelines<InstancedMaterialSpecializer>>();
}

/// O `MeshUniform` de uma entidade instanciada (o `mesh[0]` do template), como bytes de storage.
pub fn instance_mesh_uniform(
    transform: &GlobalTransform,
    first_vertex_index: u32,
    metadata_index: u32,
    shadow_receiver: bool,
) -> Vec<u8> {
    let mut flags = if shadow_receiver {
        MeshFlags::SHADOW_RECEIVER
    } else {
        MeshFlags::empty()
    };
    flags |= MeshFlags::NO_FRUSTUM_CULLING;
    if transform.affine().matrix3.determinant().is_sign_positive() {
        flags |= MeshFlags::SIGN_DETERMINANT_MODEL_3X3;
    }
    // Sem LOD: índice u16::MAX nos bits baixos (como `MeshFlags::from_components`).
    flags |= MeshFlags::from_bits_retain(u16::MAX as u32);
    let world_from_local: Affine3 = transform.affine().into();
    let transforms = MeshTransforms {
        world_from_local,
        previous_world_from_local: world_from_local,
        flags: flags.bits(),
    };
    let uniform = MeshUniform::new(
        &transforms,
        first_vertex_index,
        Default::default(),
        None,
        None,
        None,
        None,
        Some(metadata_index),
    );
    let mut buffer = encase::StorageBuffer::new(Vec::<u8>::new());
    buffer
        .write(&[uniform])
        .expect("MeshUniform: falha ao serializar");
    buffer.into_inner()
}

/// Recursos para montar o grupo 2 (o `mesh[]` próprio) de um desenho instanciado.
#[derive(SystemParam)]
pub struct InstanceMeshBindGroups<'w> {
    device: Res<'w, RenderDevice>,
    cache: Res<'w, PipelineCache>,
    mesh_pipeline: Option<Res<'w, MeshPipeline>>,
    allocator: Res<'w, MeshAllocator>,
    fallback: Option<Res<'w, MeshMetadataFallbackBuffer>>,
}

impl InstanceMeshBindGroups<'_> {
    /// Bind group do grupo 2 com um `MeshUniform` para `transform` e a mesh `mesh` (o slab de
    /// metadados dela, ou o de fallback do Bevy). `None` se a mesh não estiver no alocador.
    pub fn create(
        &self,
        mesh: AssetId<Mesh>,
        transform: &GlobalTransform,
        shadow_receiver: bool,
    ) -> Option<BindGroup> {
        let mesh_pipeline = self.mesh_pipeline.as_ref()?;
        let vertices = self.allocator.mesh_vertex_slice(&mesh)?;
        let (metadata_buffer, metadata_index) = match self.allocator.mesh_metadata_slice(&mesh) {
            Some(s) => (s.buffer, s.range.start),
            None => (&self.fallback.as_ref()?.buffer, 0),
        };
        let bytes = instance_mesh_uniform(
            transform,
            vertices.range.start,
            metadata_index,
            shadow_receiver,
        );
        let uniform = self.device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("prism_instanced_mesh_uniform"),
            contents: &bytes,
            usage: BufferUsages::STORAGE,
        });
        let layout = self
            .cache
            .get_bind_group_layout(&mesh_pipeline.mesh_layouts.model_only);
        Some(self.device.create_bind_group(
            Some("prism_instanced_mesh_bind_group"),
            &layout,
            &[
                BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 9,
                    resource: metadata_buffer.as_entire_binding(),
                },
            ],
        ))
    }
}

/// Bind group do material (grupo 3) do asset `material`, preparado pelo `MaterialPlugin` do
/// Bevy (sem precisar de `MeshMaterial3d` na entidade). `None` enquanto não estiver pronto.
pub fn material_bind_group<'w>(
    materials: &'w ErasedRenderAssets<PreparedMaterial>,
    allocators: &'w MaterialBindGroupAllocators,
    material: UntypedAssetId,
) -> Option<&'w BindGroup> {
    let allocator = allocators.get(&material.type_id())?;
    let prepared = materials.get(material)?;
    allocator.get(prepared.binding.group)?.bind_group()
}

/// Os recursos de [`material_bind_group`], para um `RenderCommand`.
pub type MaterialBindGroupParam = (
    bevy::ecs::system::lifetimeless::SRes<ErasedRenderAssets<PreparedMaterial>>,
    bevy::ecs::system::lifetimeless::SRes<MaterialBindGroupAllocators>,
);
