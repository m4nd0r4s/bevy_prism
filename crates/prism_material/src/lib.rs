//! Surface materials (Fase 3): contrato `surface@1`, templates por pass,
//! `#[derive(SurfaceMaterial)]` e globals.
//!
//! - [`contract`]: o módulo WESL `bevy_prism::surface` (o que o usuário importa).
//! - [`material`]: o trait/derive [`SurfaceMaterial`], [`Blend`],
//!   [`ShadingModel`], [`Cull`], [`RenderMethod`] e o módulo gerado `prism_generated::<nome>`.
//! - [`plugin`]: o registro com [`SurfaceMaterialAppExt::add_surface_material`].
//! - [`codegen`]: preenche os templates de vertex/fragment/prepass do `prism_bevy_compat` para
//!   um material e registra os shaders gerados.
//! - [`specialize`]: o `Material::specialize` comum (defs `PRISM_*`, features, variantes,
//!   `cull_mode` em todos os passes, profundidade).
//! - [`fields`]: campos por nome ([`fields::MatFields`], gerado pelo derive) para o `.mat.ron`,
//!   o inspector e o save-back (Fase 4).
//! - [`types`]: [`SurfaceMaterialTypes`], os tipos registrados com leitura/escrita por nome
//!   (inspector, `save_material_as`).
//! - [`consumer`]: materiais que leem compute como consumidores no grafo da GPU.
//! - [`instance`]: `#[instance]` (parâmetros por entidade via `GpuComponentArrayBuffer`).
//! - [`globals`]: `MaterialGlobals` (reexport do `prism_gpu`).
//! - [`post`]: `PostProcessMaterial` (pós-processamento por câmera, Fase 5 §3.2) e o registro
//!   com [`PostProcessMaterialAppExt::add_post_process_material`](post::PostProcessMaterialAppExt).
//! - `material2d` e `sprite` (feature `2d`, Fase 5 §4): `SurfaceMaterial2d` (`impl
//!   Material2d`, contrato `bevy_prism::surface2d@1`) e `SpriteSurface` (`SpriteMaterial<M>`).
//! - [`PrismMaterialPlugin`]: registra `bevy_prism::surface` e `bevy_prism::compat`.
//!
//! Ver `docs/surface-contract.md` e `docs/phase-3-design.md` na raiz do repositório.

#![warn(missing_docs)]

extern crate self as prism_material;

pub mod codegen;
#[cfg(feature = "debug")]
mod complexity;
pub mod consumer;
pub mod contract;
pub mod error_material;
pub mod fields;
pub mod instance;
pub mod material;
#[cfg(feature = "2d")]
pub mod material2d;
pub mod plugin;
pub mod post;
pub mod record;
pub mod shading;
pub mod specialize;
#[cfg(feature = "2d")]
pub mod sprite;
pub mod types;

/// `MaterialGlobals` (`docs/phase-3-design.md` §5.1); mora no `prism_gpu` para os kernels também
/// poderem usá-los.
pub use prism_gpu::globals;

pub use contract::{
    LIGHT_CONTRACT_VERSION, LIGHT_MODULE, LIGHT_WESL, SURFACE_CONTRACT_VERSION, SURFACE_MODULE,
    SURFACE_WESL,
};
pub use error_material::{ErrorMaterial, MaterialQuarantine, RestoreQuarantined};
pub use material::{
    Blend, Cull, RenderMethod, ShadingModel, SurfaceFeatures, SurfaceMaterial, SurfaceMaterialInfo,
};
pub use plugin::SurfaceMaterialAppExt;
pub use types::{SurfaceMaterialType, SurfaceMaterialTypes};

use bevy::prelude::*;
use prism_shader::GeneratedModulesAppExt;

/// `@group` do material no Bevy 0.20 (A8): os globals de material usam este grupo.
pub const MATERIAL_BIND_GROUP: u32 = 3;

/// Primeiro `@binding` dos globals no grupo do material (§4.2: 110–125).
pub const GLOBALS_FIRST_BINDING: u32 = 110;

/// Plugin dos surface materials: registra os módulos WESL `bevy_prism::surface` e
/// `bevy_prism::light` (contratos), `bevy_prism::light_std` (helpers de luz),
/// `bevy_prism::shading::*` (modelos prontos), `bevy_prism::compat` (mapeamento para o PBR do
/// Bevy), `bevy_prism::scene` (profundidade da
/// cena, parte mínima) e a detecção do hook `vertex()`.
/// Adicione depois dos `DefaultPlugins`.
pub struct PrismMaterialPlugin;

impl Plugin for PrismMaterialPlugin {
    fn build(&self, app: &mut App) {
        contract::register_surface_contract(app);
        // Fase 5 §5.6: quarentena de material (o material de erro e o "voltar").
        error_material::build(app);
        // Fase 4 §4: `bevy_prism::debug` (sempre importável) e o módulo dos templates.
        prism_debug::install(app);
        if let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() {
            let _ = shaders.insert(
                specialize::storage_limit_shader().id(),
                Shader::from_wgsl(
                    specialize::STORAGE_LIMIT_SHADER_SOURCE,
                    "prism/storage_limit_exceeded.wgsl",
                ),
            );
        }
        if app.world().contains_resource::<Assets<Shader>>() {
            for (module, source) in shading::SHADING_MODULES {
                app.register_wesl_module(module, source);
            }
            app.register_wesl_module(
                prism_bevy_compat::material::COMPAT_MODULE,
                prism_bevy_compat::material::COMPAT_WESL,
            )
            .register_wesl_module(
                prism_bevy_compat::material::SCENE_MODULE,
                prism_bevy_compat::material::SCENE_WESL,
            )
            .register_wesl_module(
                prism_bevy_compat::material::LIGHT_STD_MODULE,
                prism_bevy_compat::material::LIGHT_STD_WESL,
            )
            .register_wesl_module(
                prism_bevy_compat::post::POST_MODULE,
                prism_bevy_compat::post::POST_WESL,
            )
            .register_wesl_module(
                prism_debug::DEBUG_SURFACE_MODULE,
                prism_debug::DEBUG_SURFACE_WESL,
            )
            .init_resource::<plugin::SurfaceHooks>()
            .init_resource::<plugin::PendingTemplates>()
            .init_resource::<post::PendingPostTemplates>()
            .init_resource::<plugin::SurfaceDiagnostics>()
            .add_systems(
                PostUpdate,
                (plugin::sync_vertex_hooks, plugin::validate_user_modules)
                    .after(prism_shader::ShaderGateSystems),
            )
            // prism-0cz.31: templates só depois do módulo do usuário carregar.
            .add_systems(
                PostUpdate,
                (
                    plugin::flush_pending_templates,
                    post::flush_pending_post_templates,
                )
                    .after(prism_shader::ShaderGateSystems)
                    .before(plugin::sync_vertex_hooks),
            );
            // Modo `Complexity` (prism-sjr.30): mede o WGSL composto das variantes vistas.
            #[cfg(feature = "debug")]
            app.add_systems(
                PostUpdate,
                complexity::measure_complexity.after(prism_shader::ShaderGateSystems),
            );
            plugin::install_gate_validator(app);
            #[cfg(feature = "2d")]
            material2d::install(app);
        }
    }
}

/// O que é preciso para escrever e registrar surface materials.
pub mod prelude {
    pub use crate::PrismMaterialPlugin;
    pub use crate::globals::{MaterialGlobals, MaterialGlobalsAppExt};
    pub use crate::material::{
        Blend, Cull, RenderMethod, ShadingModel, SurfaceMaterial, SurfaceMaterialInfo,
    };
    #[cfg(feature = "2d")]
    pub use crate::material2d::{SurfaceMaterial2d, SurfaceMaterial2dAppExt};
    pub use crate::plugin::SurfaceMaterialAppExt;
    pub use crate::post::{
        PostCore, PostProcessMaterial, PostProcessMaterialAppExt, PostReads, PostStage, PostWeight,
    };
    #[cfg(feature = "2d")]
    pub use crate::sprite::{SpriteSurface, SpriteSurfaceAppExt};
}

/// Caminhos usados pelo código gerado por `#[derive(SurfaceMaterial)]`. Não é API pública.
#[doc(hidden)]
pub mod __private {
    pub use crate::fields::__private as fields;
    pub use bevy::app::App;
    pub use bevy::asset::Handle;
    pub use bevy::ecs::component::Component;
    pub use bevy::ecs::query::{Changed, QueryItem};
    pub use bevy::ecs::system::SystemParamItem;
    pub use bevy::image::Image;
    pub use bevy::reflect::{Reflect, TypePath};
    pub use prism_bevy_compat::material::{
        AlphaMode, AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout,
        BindGroupLayoutEntry, GpuComponentArrayBuffer, Material, MaterialPipeline,
        MaterialPipelineKey, MeshVertexBufferLayoutRef, OpaqueRendererMethod, RenderDevice,
        RenderPipelineDescriptor, ShaderBuffer, ShaderDefVal, ShaderRef,
        SpecializedMeshPipelineError,
    };
    #[cfg(feature = "2d")]
    pub use prism_bevy_compat::material2d::{
        AlphaMode2d, MATERIAL_2D_BIND_GROUP, Material2d, Material2dKey, Material2dPipeline,
        MaterialExtension2d,
    };
    pub use prism_bevy_compat::post::{PostDescriptor, PostEffect};
    pub use prism_debug as debug;
    pub use prism_gpu as gpu;
    pub use prism_graph as graph;
    pub use prism_shader as shader;
    pub use std::borrow::Cow;
}
