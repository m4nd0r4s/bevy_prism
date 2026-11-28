//! Tipos do `bevy_pbr`/`bevy_render` usados pelos surface materials (Fase 3) e as fontes WESL
//! que conhecem os internals do PBR do Bevy 0.20.1 (`docs/phase-3-design.md` §1, §3).
//!
//! - Reexports: [`Material`], [`MaterialPipeline`], [`MaterialPipelineKey`], [`MeshPipelineKey`],
//!   [`StandardMaterialFlags`], [`MaterialPlugin`], [`OpaqueRendererMethod`],
//!   `GpuComponentArray*`, [`ShaderBuffer`], [`AsBindGroup`] e amigos. Só esta crate pode nomeá-los
//!   a partir do Bevy (`tests/boundary.rs`).
//! - [`COMPAT_WESL`]: o módulo `bevy_prism::compat` (`surface_input`, `pbr_input_from_surface`,
//!   `surface_world_normal`, `time()`), único WESL que importa `bevy_pbr`.
//! - [`templates`]: os templates de vertex/fragment/prepass, com marcadores `{{…}}` que o
//!   `prism_material::codegen` preenche.

pub use bevy::material::{AlphaMode, OpaqueRendererMethod};
pub use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::mesh::{Mesh, MeshAttributeCompressionFlags};
pub use bevy::pbr::{
    DefaultOpaqueRendererMethod, Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin,
    MeshPipelineKey, StandardMaterialFlags,
};
pub use bevy::render::gpu_component_array_buffer::{
    GpuComponentArray, GpuComponentArrayBuffer, GpuComponentArrayBufferPlugin,
};
pub use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout, BindGroupLayoutEntry,
    BindlessDescriptor, BindlessSlabResourceLimit, BlendComponent, BlendFactor, BlendOperation,
    BlendState, CompareFunction, DepthBiasState, DepthStencilState, Face, RenderPipelineDescriptor,
    ShaderType, SpecializedMeshPipelineError, StencilState, TextureFormat,
};
pub use bevy::render::renderer::RenderDevice;
pub use bevy::render::storage::ShaderBuffer;
pub use bevy::shader::{ShaderDefVal, ShaderRef};

/// Caminho WESL do módulo de compatibilidade.
pub const COMPAT_MODULE: &str = "bevy_prism::compat";

/// Fonte WESL de `bevy_prism::compat` (mapeamento `Surface` → `PbrInput`).
pub const COMPAT_WESL: &str = include_str!("wesl/compat.wesl");

/// Caminho WESL do módulo `bevy_prism::scene` (parte mínima: profundidade da cena).
pub const SCENE_MODULE: &str = "bevy_prism::scene";

/// Fonte WESL de `bevy_prism::scene` (`scene_depth_linear`, `fragment_depth_linear`,
/// `has_scene_depth`; usa a depth do prepass do Bevy).
pub const SCENE_WESL: &str = include_str!("wesl/scene.wesl");

/// Caminho WESL dos helpers de luz (`bevy_prism::light_std`, Fase 5 §2.2).
pub const LIGHT_STD_MODULE: &str = "bevy_prism::light_std";

/// Fonte WESL de `bevy_prism::light_std`: `standard`, `standard_diffuse`, `standard_ambient`,
/// `lambert`, `half_lambert`, `specular_ggx`, `fresnel_schlick` sobre os tipos do contrato
/// `bevy_prism::light@1` (o PBR do Bevy 0.20.1 por baixo).
pub const LIGHT_STD_WESL: &str = include_str!("wesl/light_std.wesl");

/// Templates por pass (texto com marcadores; ver `prism_material::codegen`).
///
/// Marcadores: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}` (caminho WESL do módulo do usuário, por
/// exemplo `package::materials::rock`), `{{GEN_MODULE}}` (`prism_generated::rock`, que tem de
/// exportar `params.flags: u32` e `params.alpha_cutoff: f32`), `{{HAS_VERTEX_HOOK}}` e as
/// seções `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}`.
///
/// Luz própria (light@1): seções `{{#CUSTOM_LIGHT}}`/`{{^CUSTOM_LIGHT}}` no fragment, o
/// marcador `{{CUSTOM_LIGHTING}}` (o texto de [`LIGHT`](templates::LIGHT)) e, dentro dele,
/// `{{LIGHT_FN}}`/`{{AMBIENT_FN}}` (caminhos WESL completos das funções).
///
/// Varyings do usuário (`struct Varyings`): `{{PRISM_IO}}` (o [`IO`](templates::IO) preenchido,
/// ou vazio), `{{VERTEX_OUTPUT}}` (`PrismVertexOutput` ou `VertexOutput`), `{{FRAGMENT_INPUT}}`
/// (`pin: PrismVertexOutput` ou `in: VertexOutput`), `{{VARYINGS_DECL}}`/`{{VARYINGS_PTR}}`
/// (e os `_PREV_` do motion vector), `{{VARYINGS_PACK}}`, `{{VARYINGS_UNPACK}}` (define `in` e
/// `vary`), `{{VARYINGS_ARG}}` e, no `IO`, `{{VARYINGS_FIELDS}}`.
pub mod templates {
    /// Vertex shader único (main pass, prepass, deferred e sombras).
    pub const VERTEX: &str = include_str!("wesl/templates/vertex.wesl.in");
    /// Fragment do main pass (forward/OIT) e do G-buffer (deferred).
    pub const FRAGMENT: &str = include_str!("wesl/templates/fragment.wesl.in");
    /// Fragment do prepass e das sombras.
    pub const PREPASS: &str = include_str!("wesl/templates/prepass.wesl.in");
    /// `PrismVertexOutput` (campos do Bevy nas mesmas locations + varyings a partir da 10) e
    /// `prism_to_vertex_output`, inseridos nos três templates quando há `Varyings`.
    pub const IO: &str = include_str!("wesl/templates/io.wesl.in");
    /// `fn custom_lighting(p: PbrInput, s: Surface) -> vec4<f32>` (light@1, Fase 5 §2.3):
    /// inserido no [`FRAGMENT`] (marcador `{{CUSTOM_LIGHTING}}`, seção `{{#CUSTOM_LIGHT}}`) dos
    /// materiais `Custom`/`Toon`/`Foliage`/`Cloth`; chama `{{LIGHT_FN}}` por luz e
    /// `{{AMBIENT_FN}}` uma vez.
    pub const LIGHT: &str = include_str!("wesl/templates/light.wesl.in");
}

/// No prepass só-de-profundidade e nas sombras (`PREPASS_PIPELINE` sem
/// `NORMAL_PREPASS_OR_DEFERRED_PREPASS`) o `Vertex` do Bevy não traz a normal. Acrescenta
/// `Mesh::ATTRIBUTE_NORMAL` na location 3 do buffer de vértices (se a mesh tiver normais) e os
/// defs `PRISM_PREPASS_NORMALS` (+ `PRISM_PREPASS_NORMALS_COMPRESSED`), para o hook `vertex()`
/// receber a normal real nesses passes (`docs/phase-3-design.md` §3.3). Devolve `true` se
/// acrescentou.
pub fn add_prepass_normal_attribute(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    let defs = &descriptor.vertex.shader_defs;
    if !has_def(defs, "PREPASS_PIPELINE")
        || has_def(defs, "NORMAL_PREPASS_OR_DEFERRED_PREPASS")
        || !layout.0.contains(Mesh::ATTRIBUTE_NORMAL)
    {
        return Ok(false);
    }
    let Some(buffer) = descriptor.vertex.buffers.first_mut() else {
        return Ok(false);
    };
    if buffer.attributes.iter().any(|a| a.shader_location == 3) {
        return Ok(false);
    }
    // Mesmo buffer intercalado: o layout de um atributo só traz o offset certo.
    let single = layout
        .0
        .get_layout(&[Mesh::ATTRIBUTE_NORMAL.at_shader_location(3)])?;
    buffer.attributes.extend(single.attributes);
    let compressed = layout
        .0
        .get_attribute_compression()
        .contains(MeshAttributeCompressionFlags::COMPRESS_NORMAL);
    let defs = &mut descriptor.vertex.shader_defs;
    defs.push("PRISM_PREPASS_NORMALS".into());
    if compressed {
        defs.push("PRISM_PREPASS_NORMALS_COMPRESSED".into());
    }
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.push("PRISM_PREPASS_NORMALS".into());
    }
    Ok(true)
}

/// Um recurso contado por estágio do layout de um pipeline de render (R5, prism-aov.28 e
/// prism-aov.38).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutStorageBuffer {
    /// `@group`.
    pub group: u32,
    /// `@binding`.
    pub binding: u32,
    /// Rótulo do bind group layout (`mesh_view_layout`, `<nome>_material`, ...).
    pub layout: String,
    /// Quantos conta (binding arrays contam cada elemento).
    pub count: u32,
}

/// Tipo de recurso limitado por estágio no wgpu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutResourceKind {
    /// Storage buffer.
    StorageBuffer,
    /// Storage texture.
    StorageTexture,
    /// Uniform buffer.
    UniformBuffer,
}

/// Os recursos de `kind` do layout de `descriptor` visíveis no vertex e no fragment (`(vertex,
/// fragment)`). É o que o wgpu soma contra `max_*_per_shader_stage` ao criar o pipeline layout.
pub fn layout_resources_per_stage(
    descriptor: &RenderPipelineDescriptor,
    kind: LayoutResourceKind,
) -> (Vec<LayoutStorageBuffer>, Vec<LayoutStorageBuffer>) {
    use bevy::render::render_resource::{BindingType, BufferBindingType, ShaderStages};
    let (mut vertex, mut fragment) = (Vec::new(), Vec::new());
    for (group, layout) in descriptor.layout.iter().enumerate() {
        for e in &layout.entries {
            let this = match e.ty {
                BindingType::Buffer {
                    ty: BufferBindingType::Storage { .. },
                    ..
                } => LayoutResourceKind::StorageBuffer,
                BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    ..
                } => LayoutResourceKind::UniformBuffer,
                BindingType::StorageTexture { .. } => LayoutResourceKind::StorageTexture,
                _ => continue,
            };
            if this != kind {
                continue;
            }
            let b = LayoutStorageBuffer {
                group: group as u32,
                binding: e.binding,
                layout: layout.label.to_string(),
                count: e.count.map_or(1, |c| c.get()),
            };
            if e.visibility.contains(ShaderStages::VERTEX) {
                vertex.push(b.clone());
            }
            if e.visibility.contains(ShaderStages::FRAGMENT) {
                fragment.push(b);
            }
        }
    }
    (vertex, fragment)
}

/// Storage buffers do layout de `descriptor` visíveis no vertex e no fragment (`(vertex,
/// fragment)`); ver [`layout_resources_per_stage`].
pub fn storage_buffers_per_stage(
    descriptor: &RenderPipelineDescriptor,
) -> (Vec<LayoutStorageBuffer>, Vec<LayoutStorageBuffer>) {
    layout_resources_per_stage(descriptor, LayoutResourceKind::StorageBuffer)
}

/// Shader def booleano presente em `defs`?
pub fn has_def(defs: &[ShaderDefVal], name: &str) -> bool {
    defs.iter()
        .any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == name))
}

/// Contagem dos lotes da fase `Opaque3d` no render world, somada sobre as views (para verificar
/// que entidades com o mesmo material e o mesmo mesh saem num único lote; prism-aov.13).
///
/// No Bevy 0.20.1 a fase é "binned": cada *batch set* multidraw é **uma** chamada de desenho
/// (multi-draw indireto, uma entrada por mesh), cada bin "batchable" é um desenho instanciado e
/// cada entidade "unbatchable" é um desenho próprio. Os internos de cada batch set são
/// `pub(crate)`; o que dá para contar de fora está aqui.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseBatches {
    /// Views com a fase.
    pub views: usize,
    /// Batch sets multidraw (um multi-draw cada).
    pub multidraw_batch_sets: usize,
    /// Bins batchable sem multidraw (um desenho instanciado cada).
    pub batchable_bins: usize,
    /// Entidades nesses bins.
    pub batchable_entities: usize,
    /// Entidades que não fazem lote (um desenho cada).
    pub unbatchable_entities: usize,
}

impl PhaseBatches {
    /// Número de chamadas de desenho (multi-draw conta como uma).
    pub fn draw_calls(&self) -> usize {
        self.multidraw_batch_sets + self.batchable_bins + self.unbatchable_entities
    }
}

/// [`PhaseBatches`] da fase `Opaque3d` (main pass opaco) no `render_world`.
pub fn opaque_3d_batches(render_world: &bevy::prelude::World) -> PhaseBatches {
    use bevy::core_pipeline::core_3d::Opaque3d;
    use bevy::render::render_phase::ViewBinnedRenderPhases;
    let mut out = PhaseBatches::default();
    let Some(phases) = render_world.get_resource::<ViewBinnedRenderPhases<Opaque3d>>() else {
        return out;
    };
    for phase in phases.0.values() {
        out.views += 1;
        out.multidraw_batch_sets += phase.multidrawable_meshes.len();
        out.batchable_bins += phase.batchable_meshes.len();
        out.batchable_entities += phase
            .batchable_meshes
            .values()
            .map(|b| b.entities().len())
            .sum::<usize>();
        out.unbatchable_entities += phase
            .unbatchable_meshes
            .values()
            .map(|u| u.entities.len())
            .sum::<usize>();
    }
    out
}
