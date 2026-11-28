//! Caminho instanciado próprio do Prism para surface materials (`GpuInstances` + material;
//! `docs/phase-3-design.md` §3.8, prism-aov.21).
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
//! Main pass (forward) numa fase ordenada (`Transparent3d`). Desde a v0.3.2 (prism-aov.22) também
//! as fases **binned** de profundidade, como itens `NonMesh`: `Shadow` (cascatas direcionais e
//! faces de luzes pontuais/spot), `Opaque3dPrepass`/`AlphaMask3dPrepass` (depth, normal e motion
//! prepass) e `Opaque3dDeferred`/`AlphaMask3dDeferred` (G-buffer). O pipeline sai do
//! `PrepassPipelineSpecializer` do Bevy com os shaders instanciados no lugar dos do material
//! (ver [`InstancedPrepassSpecializer`]). Meshes com morph targets ou skinning não são suportadas.

use std::sync::Arc;

use bevy::asset::UntypedAssetId;
use bevy::ecs::system::SystemParam;
use bevy::material::MaterialProperties;
use bevy::material::key::{ErasedMaterialPipelineKey, ErasedMeshPipelineKey};
use bevy::material::{OpaqueRendererMethod, RenderPhaseType};
use bevy::math::Affine3;
use bevy::mesh::BaseMeshPipelineKey;
use bevy::pbr::{
    DeferredFragmentShader, DeferredVertexShader, LightKeyCache, MATERIAL_BIND_GROUP_INDEX,
    MaterialPipeline, MeshFlags, MeshPipeline, MeshPipelineKey, MeshTransforms, MeshUniform,
    PreparedMaterial, PrepassFragmentShader, PrepassPipeline, PrepassPipelineSpecializer,
    PrepassVertexShader, ViewKeyCache, ViewKeyPrepassCache, alpha_mode_pipeline_key,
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

pub use bevy::pbr::{
    PreviousGlobalTransform, SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup,
};
pub use bevy::render::material_bind_groups::MaterialBindGroupAllocators as MaterialAllocators;

/// Def posto nos dois estágios dos pipelines instanciados (contrato §2.3).
pub const GPU_INSTANCES_DEF: &str = "PRISM_GPU_INSTANCES";

/// Label do pipeline instanciado (prism-0cz.26, `docs/phase-5-design.md` §5.4): o
/// `prism_material_<nome>_<pass>` que o `specialize` do surface material pôs vira
/// `prism_material_<nome>_instanced_<pass>` (o painel Materials, o contador de pipelines por
/// prefixo e a atribuição de erros acham o dono); um material sem esse label fica com
/// `fallback`.
pub fn instanced_label(label: Option<&str>, fallback: &str) -> String {
    match label.and_then(|l| {
        l.strip_prefix("prism_material_")
            .and_then(|rest| rest.rsplit_once('_'))
    }) {
        Some((name, pass)) if !name.is_empty() && !name.ends_with("_instanced") => {
            format!("prism_material_{name}_instanced_{pass}")
        }
        _ => label
            .filter(|l| l.contains("_instanced_"))
            .map_or_else(|| fallback.to_string(), str::to_string),
    }
}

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
        // Sem prepass no material, as instâncias não estão no normal prepass: a normal vem do
        // próprio fragment. Com prepass, como numa mesh comum (`LOAD_PREPASS_NORMALS`).
        if let Some(f) = descriptor.fragment.as_mut() {
            if !self.properties.prepass_enabled {
                f.shader_defs
                    .retain(|d| d != &ShaderDefVal::from("LOAD_PREPASS_NORMALS"));
            }
            f.shader_defs.push(GPU_INSTANCES_DEF.into());
        }
        descriptor.vertex.shader_defs.push(GPU_INSTANCES_DEF.into());
        if let Some(specialize) = self.properties.user_specialize {
            let pipeline = MaterialPipeline {
                mesh_pipeline: self.mesh_pipeline.clone(),
            };
            specialize(&pipeline, &mut descriptor, layout, key.material)?;
        }
        descriptor.label = Some(
            instanced_label(
                descriptor.label.as_deref(),
                "prism_instanced_material_pipeline",
            )
            .into(),
        );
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
    prepass_pipeline: Option<Res<'w, PrepassPipeline>>,
    prepass_keys: Option<Res<'w, ViewKeyPrepassCache>>,
    light_keys: Option<Res<'w, LightKeyCache>>,
    prepass_pipelines: ResMut<'w, SpecializedMeshPipelines<InstancedPrepassSpecializer>>,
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

/// Os shaders instanciados de um material (gerados com `PRISM_GPU_INSTANCES`).
#[derive(Clone, Debug)]
pub struct InstancedShaders {
    /// Vertex (todos os passes).
    pub vertex: Handle<Shader>,
    /// Fragment do main pass e do G-buffer (deferred).
    pub fragment: Handle<Shader>,
    /// Fragment do prepass e das sombras.
    pub prepass: Handle<Shader>,
}

/// Fase binned de profundidade de um desenho instanciado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DepthPhase {
    /// `Shadow` (views de sombra).
    Shadow,
    /// `Opaque3dPrepass`.
    OpaquePrepass,
    /// `AlphaMask3dPrepass`.
    AlphaMaskPrepass,
    /// `Opaque3dDeferred` (G-buffer).
    OpaqueDeferred,
    /// `AlphaMask3dDeferred`.
    AlphaMaskDeferred,
}

/// Pipeline de profundidade especializado de um desenho instanciado.
#[derive(Clone, Copy, Debug)]
pub struct InstancedDepthPipeline {
    /// O pipeline (no `PipelineCache`).
    pub id: CachedRenderPipelineId,
    /// A fase em que o item entra.
    pub phase: DepthPhase,
}

/// Especializa o pipeline instanciado de profundidade (prepass, deferred e sombras): o
/// `PrepassPipelineSpecializer` do Bevy com as propriedades do material, mas com os shaders
/// instanciados nos rótulos `Prepass*`/`Deferred*`, e o def `PRISM_GPU_INSTANCES`.
pub struct InstancedPrepassSpecializer {
    prepass: PrepassPipeline,
    properties: Arc<MaterialProperties>,
    shaders: InstancedShaders,
}

/// Chave do pipeline de profundidade: a do material + os três shaders instanciados.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct InstancedPrepassKey {
    material: ErasedMaterialPipelineKey,
    shaders: [AssetId<Shader>; 3],
}

/// Cópia de `p` com os shaders de prepass/deferred trocados pelos instanciados.
fn instanced_properties(p: &MaterialProperties, s: &InstancedShaders) -> MaterialProperties {
    let mut out = MaterialProperties {
        render_method: p.render_method,
        alpha_mode: p.alpha_mode,
        mesh_pipeline_key_bits: p.mesh_pipeline_key_bits,
        depth_bias: p.depth_bias,
        reads_view_transmission_texture: p.reads_view_transmission_texture,
        render_phase_type: p.render_phase_type,
        material_layout: p.material_layout.clone(),
        draw_functions: p.draw_functions.clone(),
        shaders: Default::default(),
        bindless: p.bindless,
        base_specialize: p.base_specialize,
        prepass_specialize: p.prepass_specialize,
        user_specialize: p.user_specialize,
        material_key: p.material_key.clone(),
        shadows_enabled: p.shadows_enabled,
        prepass_enabled: p.prepass_enabled,
        oit_enabled: p.oit_enabled,
    };
    out.add_shader(PrepassVertexShader, s.vertex.clone());
    out.add_shader(PrepassFragmentShader, s.prepass.clone());
    out.add_shader(DeferredVertexShader, s.vertex.clone());
    out.add_shader(DeferredFragmentShader, s.fragment.clone());
    out
}

impl SpecializedMeshPipeline for InstancedPrepassSpecializer {
    type Key = InstancedPrepassKey;

    fn specialize(
        &self,
        key: Self::Key,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
    ) -> Result<RenderPipelineDescriptor, SpecializedMeshPipelineError> {
        let inner = PrepassPipelineSpecializer {
            pipeline: self.prepass.clone(),
            properties: Arc::new(instanced_properties(&self.properties, &self.shaders)),
        };
        let mut descriptor = inner.specialize(key.material, layout)?;
        descriptor.vertex.shader_defs.push(GPU_INSTANCES_DEF.into());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.push(GPU_INSTANCES_DEF.into());
        }
        descriptor.label = Some(
            instanced_label(
                descriptor.label.as_deref(),
                "prism_instanced_prepass_pipeline",
            )
            .into(),
        );
        Ok(descriptor)
    }
}

/// O que a view pede do caminho instanciado.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstancedViewPasses {
    /// O main pass desenha (falso só para material deferred numa câmera deferred: o G-buffer
    /// cuida dele).
    pub main: bool,
}

impl InstancedMaterialPipelines<'_> {
    /// Propriedades do material preparado (`None` enquanto carrega).
    fn properties(&self, material: UntypedAssetId) -> Option<Arc<MaterialProperties>> {
        let prepared = self.materials.as_ref()?.get(material)?;
        prepared
            .properties
            .material_layout
            .is_some()
            .then(|| prepared.properties.clone())
    }

    /// Índice do bind group do material no alocador do Bevy (chave das fases binned).
    pub fn material_bind_group_index(&self, material: UntypedAssetId) -> Option<u32> {
        Some(self.materials.as_ref()?.get(material)?.binding.group.0)
    }

    /// O material entra no main pass desta view? Falso para material deferred numa câmera com
    /// `DeferredPrepass` (o G-buffer cuida dele).
    pub fn draws_main_pass(&self, material: UntypedAssetId, deferred_view: bool) -> bool {
        match self.properties(material) {
            Some(p) => !(deferred_view && is_deferred(&p)),
            None => true,
        }
    }

    /// Pipeline da view de sombra `view` (cascata direcional ou face de luz pontual/spot).
    /// `Ok(None)`: material sem sombras (`shadows = false`), carregando, ou view sem chave.
    pub fn specialize_shadow(
        &mut self,
        view: &ExtractedView,
        material: UntypedAssetId,
        mesh: &RenderMesh,
        shaders: &InstancedShaders,
    ) -> Result<Option<InstancedDepthPipeline>, InstancedSpecializeError> {
        let Some(light_key) = self
            .light_keys
            .as_ref()
            .and_then(|k| k.get(&view.retained_view_entity).copied())
        else {
            return Ok(None);
        };
        let Some(props) = self.properties(material) else {
            return Ok(None);
        };
        if !props.shadows_enabled {
            return Ok(None);
        }
        let mut key = light_key | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits());
        if !matches!(props.alpha_mode, AlphaMode::Opaque) {
            key |= MeshPipelineKey::MAY_DISCARD;
        }
        // Os shaders instanciados sempre leem o material.
        key |= MeshPipelineKey::PREPASS_READS_MATERIAL;
        let id = self.specialize_depth(material, mesh, shaders, &props, key)?;
        Ok(id.map(|id| InstancedDepthPipeline {
            id,
            phase: DepthPhase::Shadow,
        }))
    }

    /// Pipeline do prepass (ou do G-buffer, com `deferred_view` e material deferred) da câmera
    /// `view`. `Ok(None)`: a câmera não tem prepass, o material não entra nele (`prepass =
    /// false`, mistura, transmissão) ou ainda carrega.
    pub fn specialize_prepass(
        &mut self,
        view: &ExtractedView,
        deferred_view: bool,
        material: UntypedAssetId,
        mesh: &RenderMesh,
        shaders: &InstancedShaders,
    ) -> Result<Option<InstancedDepthPipeline>, InstancedSpecializeError> {
        let Some(view_key) = self
            .prepass_keys
            .as_ref()
            .and_then(|k| k.get(&view.retained_view_entity).copied())
        else {
            return Ok(None);
        };
        if !view_key.intersects(
            MeshPipelineKey::DEPTH_PREPASS
                | MeshPipelineKey::NORMAL_PREPASS
                | MeshPipelineKey::MOTION_VECTOR_PREPASS,
        ) && !deferred_view
        {
            return Ok(None);
        }
        let Some(props) = self.properties(material) else {
            return Ok(None);
        };
        if !props.prepass_enabled || props.reads_view_transmission_texture {
            return Ok(None);
        }
        let msaa = Msaa::from_samples(view_key.msaa_samples());
        let mut key = view_key | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits());
        match props.alpha_mode {
            AlphaMode::Opaque | AlphaMode::AlphaToCoverage | AlphaMode::Mask(_) => {
                key |= alpha_mode_pipeline_key(props.alpha_mode, &msaa);
            }
            _ => return Ok(None),
        }
        let deferred = deferred_view && is_deferred(&props);
        if deferred {
            key |= MeshPipelineKey::DEFERRED_PREPASS;
        }
        key |= MeshPipelineKey::PREPASS_READS_MATERIAL;
        let phase = match (props.render_phase_type, deferred) {
            (RenderPhaseType::Opaque, false) => DepthPhase::OpaquePrepass,
            (RenderPhaseType::Opaque, true) => DepthPhase::OpaqueDeferred,
            (RenderPhaseType::AlphaMask, false) => DepthPhase::AlphaMaskPrepass,
            (RenderPhaseType::AlphaMask, true) => DepthPhase::AlphaMaskDeferred,
            _ => return Ok(None),
        };
        let id = self.specialize_depth(material, mesh, shaders, &props, key)?;
        Ok(id.map(|id| InstancedDepthPipeline { id, phase }))
    }

    fn specialize_depth(
        &mut self,
        material: UntypedAssetId,
        mesh: &RenderMesh,
        shaders: &InstancedShaders,
        props: &Arc<MaterialProperties>,
        mesh_key: MeshPipelineKey,
    ) -> Result<Option<CachedRenderPipelineId>, InstancedSpecializeError> {
        let Some(prepass) = self.prepass_pipeline.as_ref() else {
            return Ok(None);
        };
        if mesh.key_bits.contains(BaseMeshPipelineKey::MORPH_TARGETS) {
            return Err(InstancedSpecializeError::MorphTargets);
        }
        let key = InstancedPrepassKey {
            material: ErasedMaterialPipelineKey {
                type_id: material.type_id(),
                mesh_key: ErasedMeshPipelineKey::new(mesh_key),
                material_key: props.material_key.clone(),
            },
            shaders: [
                shaders.vertex.id(),
                shaders.fragment.id(),
                shaders.prepass.id(),
            ],
        };
        let specializer = InstancedPrepassSpecializer {
            prepass: (**prepass).clone(),
            properties: props.clone(),
            shaders: shaders.clone(),
        };
        self.prepass_pipelines
            .specialize(&self.cache, &specializer, key, &mesh.layout)
            .map(Some)
            .map_err(InstancedSpecializeError::Pipeline)
    }
}

fn is_deferred(p: &MaterialProperties) -> bool {
    matches!(p.render_method, OpaqueRendererMethod::Deferred)
}

/// Registra no render world os recursos do caminho instanciado.
pub fn init_instanced_material(render_app: &mut SubApp) {
    render_app
        .init_resource::<SpecializedMeshPipelines<InstancedMaterialSpecializer>>()
        .init_resource::<SpecializedMeshPipelines<InstancedPrepassSpecializer>>();
}

/// O `MeshUniform` de uma entidade instanciada (o `mesh[0]` do template), como bytes de storage.
///
/// `previous` é o transform do frame anterior (o [`PreviousGlobalTransform`] que o Bevy mantém
/// em toda entidade com `Mesh3d` quando há câmera ativa; prism-aov.45): vira o
/// `previous_world_from_local` dos motion vectors. Sem ele, o atual (sem movimento).
pub fn instance_mesh_uniform(
    transform: &GlobalTransform,
    previous: Option<&PreviousGlobalTransform>,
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
    let previous_world_from_local: Affine3 = previous.map_or(world_from_local, |p| p.0.into());
    let transforms = MeshTransforms {
        world_from_local,
        previous_world_from_local,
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
    /// Bind group do grupo 2 com um `MeshUniform` para `transform` (e `previous`, o do frame
    /// anterior, para os motion vectors) e a mesh `mesh` (o slab de metadados dela, ou o de
    /// fallback do Bevy). `None` se a mesh não estiver no alocador.
    pub fn create(
        &self,
        mesh: AssetId<Mesh>,
        transform: &GlobalTransform,
        previous: Option<&PreviousGlobalTransform>,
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
            previous,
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

#[cfg(test)]
mod tests {
    use super::instanced_label;

    #[test]
    fn instanced_labels() {
        let f = "prism_instanced_material_pipeline";
        assert_eq!(
            instanced_label(Some("prism_material_grass_main"), f),
            "prism_material_grass_instanced_main"
        );
        assert_eq!(
            instanced_label(Some("prism_material_lab_rock_prepass"), f),
            "prism_material_lab_rock_instanced_prepass"
        );
        assert_eq!(
            instanced_label(Some("prism_material_grass_instanced_main"), f),
            "prism_material_grass_instanced_main"
        );
        assert_eq!(instanced_label(Some("pbr_opaque_mesh_pipeline"), f), f);
        assert_eq!(instanced_label(None, f), f);
    }
}
