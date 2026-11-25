//! Tipos do `bevy_pbr`/`bevy_render` usados pelos surface materials (Fase 3) e as fontes WESL
//! que conhecem os internals do PBR do Bevy 0.20.1 (`docs/fase-3-design.md` §1, §3).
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
pub use bevy::pbr::{
    DefaultOpaqueRendererMethod, Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin,
    MeshPipelineKey, StandardMaterialFlags,
};
pub use bevy::render::gpu_component_array_buffer::{
    GpuComponentArray, GpuComponentArrayBuffer, GpuComponentArrayBufferPlugin,
};
pub use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout, BindGroupLayoutEntry,
    BindlessDescriptor, BindlessSlabResourceLimit, CompareFunction, DepthBiasState,
    DepthStencilState, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    StencilState, TextureFormat,
};
pub use bevy::render::renderer::RenderDevice;
pub use bevy::render::storage::ShaderBuffer;
pub use bevy::shader::{ShaderDefVal, ShaderRef};

/// Caminho WESL do módulo de compatibilidade.
pub const COMPAT_MODULE: &str = "bevy_prism::compat";

/// Fonte WESL de `bevy_prism::compat` (mapeamento `Surface` → `PbrInput`).
pub const COMPAT_WESL: &str = include_str!("wesl/compat.wesl");

/// Templates por pass (texto com marcadores; ver `prism_material::codegen`).
///
/// Marcadores: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}` (caminho WESL do módulo do usuário, por
/// exemplo `package::materials::rock`), `{{GEN_MODULE}}` (`prism_generated::rock`, que tem de
/// exportar `params.flags: u32` e `params.alpha_cutoff: f32`), `{{HAS_VERTEX_HOOK}}` e as
/// seções `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}`.
pub mod templates {
    /// Vertex shader único (main pass, prepass, deferred e sombras).
    pub const VERTEX: &str = include_str!("wesl/templates/vertex.wesl.in");
    /// Fragment do main pass (forward/OIT) e do G-buffer (deferred).
    pub const FRAGMENT: &str = include_str!("wesl/templates/fragment.wesl.in");
    /// Fragment do prepass e das sombras.
    pub const PREPASS: &str = include_str!("wesl/templates/prepass.wesl.in");
}

/// Shader def booleano presente em `defs`?
pub fn has_def(defs: &[ShaderDefVal], name: &str) -> bool {
    defs.iter()
        .any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == name))
}
