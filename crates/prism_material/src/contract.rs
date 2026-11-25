//! O contrato `bevy_prism::surface@1` (`docs/surface-contract.md`).
//!
//! O módulo WESL [`SURFACE_WESL`] é a única coisa que o shader do usuário precisa importar para
//! escrever `surface()`/`vertex()`: tipos `SurfaceInput`, `Surface`, `VertexInput`,
//! `VertexOut` e as funções `default_surface()`/`default_vertex()`. Ele **não** importa nada
//! do Bevy; o mapeamento para o PBR do Bevy vive no `compat` (`prism_bevy_compat`), que muda a
//! cada versão do Bevy sem mudar o contrato.

use bevy::prelude::*;
use prism_shader::GeneratedModulesAppExt;

/// Versão do contrato (`SURFACE_CONTRACT_VERSION` no WESL).
pub const SURFACE_CONTRACT_VERSION: u32 = 1;

/// Caminho WESL do módulo do contrato.
pub const SURFACE_MODULE: &str = "bevy_prism::surface";

/// Fonte WESL do contrato `surface@1`.
pub const SURFACE_WESL: &str = include_str!("wesl/surface.wesl");

/// Registra `bevy_prism::surface` (asset `embedded://bevy_prism/surface.wesl`) via
/// [`GeneratedModules`](prism_shader::GeneratedModules). Idempotente. Não faz nada sem
/// `Assets<Shader>` (app sem render).
pub fn register_surface_contract(app: &mut App) {
    if app.world().contains_resource::<Assets<Shader>>() {
        app.register_wesl_module(SURFACE_MODULE, SURFACE_WESL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wesl_declares_the_same_version() {
        let line = format!("const SURFACE_CONTRACT_VERSION: u32 = {SURFACE_CONTRACT_VERSION}u;");
        assert!(SURFACE_WESL.contains(&line), "surface.wesl sem `{line}`");
    }
}
