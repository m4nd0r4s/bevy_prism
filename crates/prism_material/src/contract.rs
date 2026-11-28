//! The `bevy_prism::surface@1` contract (`docs/surface-contract.md`).
//!
//! The WESL module [`SURFACE_WESL`] is the only thing the user shader needs to import to
//! write `surface()`/`vertex()`: the types `SurfaceInput`, `Surface`, `VertexInput`,
//! `VertexOut` and the functions `default_surface()`/`default_vertex()`. It does **not** import
//! anything from Bevy; the mapping to Bevy's PBR lives in `compat` (`prism_bevy_compat`), which
//! changes with each Bevy version without changing the contract.

use bevy::prelude::*;
use prism_shader::GeneratedModulesAppExt;

/// Contract version (`SURFACE_CONTRACT_VERSION` in the WESL).
pub const SURFACE_CONTRACT_VERSION: u32 = 1;

/// WESL path of the contract module.
pub const SURFACE_MODULE: &str = "bevy_prism::surface";

/// WESL source of the `surface@1` contract.
pub const SURFACE_WESL: &str = include_str!("wesl/surface.wesl");

/// Light contract version (`LIGHT_CONTRACT_VERSION` in the WESL).
pub const LIGHT_CONTRACT_VERSION: u32 = 1;

/// WESL path of the `light@1` light contract (`LightInput`, `AmbientInput`, `LIGHT_KIND_*`).
pub const LIGHT_MODULE: &str = "bevy_prism::light";

/// WESL source of the `light@1` contract (`docs/surface-contract.md` §7). Imports nothing from Bevy.
pub const LIGHT_WESL: &str = include_str!("wesl/light.wesl");

/// Registers `bevy_prism::surface` (asset `embedded://bevy_prism/surface.wesl`) and
/// `bevy_prism::light` (`embedded://bevy_prism/light.wesl`) via
/// [`GeneratedModules`](prism_shader::GeneratedModules). Idempotent. Does nothing without
/// `Assets<Shader>` (app without rendering).
pub fn register_surface_contract(app: &mut App) {
    if app.world().contains_resource::<Assets<Shader>>() {
        app.register_wesl_module(SURFACE_MODULE, SURFACE_WESL)
            .register_wesl_module(LIGHT_MODULE, LIGHT_WESL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wesl_declares_the_same_version() {
        let line = format!("const SURFACE_CONTRACT_VERSION: u32 = {SURFACE_CONTRACT_VERSION}u;");
        assert!(
            SURFACE_WESL.contains(&line),
            "surface.wesl is missing `{line}`"
        );
        let line = format!("const LIGHT_CONTRACT_VERSION: u32 = {LIGHT_CONTRACT_VERSION}u;");
        assert!(LIGHT_WESL.contains(&line), "light.wesl is missing `{line}`");
        assert!(
            !LIGHT_WESL.contains("import bevy_"),
            "light@1 does not import Bevy"
        );
    }
}
