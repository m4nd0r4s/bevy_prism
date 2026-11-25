//! Surface materials (Fase 3): contrato `surface@1`, templates por pass e (nas próximas levas)
//! `#[derive(SurfaceMaterial)]`, globals e params por instância.
//!
//! - [`contract`]: o módulo WESL `bevy_prism::surface` (o que o usuário importa).
//! - [`codegen`]: preenche os templates de vertex/fragment/prepass do `prism_bevy_compat` para
//!   um material e registra os shaders gerados.
//! - [`specialize`]: o `Material::specialize` comum (defs `PRISM_*`, `cull_mode` em todos os
//!   passes, `depth_bias`).
//! - [`PrismMaterialPlugin`]: registra `bevy_prism::surface` e `bevy_prism::compat`.
//!
//! Ver `docs/surface-contract.md` e `docs/fase-3-design.md` na raiz do repositório.

#![warn(missing_docs)]

pub mod codegen;
pub mod contract;
pub mod specialize;

pub use contract::{SURFACE_CONTRACT_VERSION, SURFACE_MODULE, SURFACE_WESL};

use bevy::prelude::*;
use prism_shader::GeneratedModulesAppExt;

/// Plugin dos surface materials: registra os módulos WESL `bevy_prism::surface` (contrato) e
/// `bevy_prism::compat` (mapeamento para o PBR do Bevy). Adicione depois dos `DefaultPlugins`.
pub struct PrismMaterialPlugin;

impl Plugin for PrismMaterialPlugin {
    fn build(&self, app: &mut App) {
        contract::register_surface_contract(app);
        if app.world().contains_resource::<Assets<Shader>>() {
            app.register_wesl_module(
                prism_bevy_compat::material::COMPAT_MODULE,
                prism_bevy_compat::material::COMPAT_WESL,
            );
        }
    }
}
