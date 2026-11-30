//! 2D (`2d` feature, `docs/phase-5-design.md` §4): the `bevy_sprite_render` types used by
//! `SurfaceMaterial2d` and `SpriteSurface`, and the WESL sources that import
//! `bevy_sprite_render` (only this crate may; `tests/boundary.rs`).
//!
//! - Reexports: [`Material2d`], [`Material2dKey`], [`Material2dPipeline`], [`Material2dPlugin`],
//!   [`MaterialExtension2d`], [`AlphaMode2d`] and [`SpriteMaterialPlugin`] (findings C7/C8).
//! - [`templates2d`]: the `vertex2d`, `fragment2d` (2D mesh) and `sprite` (fragment of a
//!   `SpriteMaterial<M>`) templates, with the `{{…}}` markers that `prism_material` fills in.
//! - [`SPRITE_WESL`]: the `bevy_prism::sprite` module (`SpriteInput`, `sprite_texture`,
//!   `sprite_final`), which wraps the functions of `bevy_sprite_render::sprite_mesh::functions`.

pub use bevy::sprite_render::{
    AlphaMode2d, Material2d, Material2dKey, Material2dPipeline, Material2dPlugin,
    MaterialExtension2d, Mesh2dPipelineKey, SpriteMaterialPlugin,
};

use crate::material::{RenderPipelineDescriptor, ShaderDefVal};

/// `@group` of the 2D material in Bevy 0.20.1 (`MATERIAL_2D_BIND_GROUP_INDEX`; the
/// `MATERIAL_BIND_GROUP` def of the 2D pipelines has this value).
pub const MATERIAL_2D_BIND_GROUP: u32 = 2;

/// First free `@binding` for a sprite extension (`SpriteMeshMaterial` uses 0–2 and, when
/// bindless, 10; C8).
pub const SPRITE_FIRST_BINDING: u32 = 100;

/// WESL path of the `bevy_prism::sprite` module.
pub const SPRITE_MODULE: &str = "bevy_prism::sprite";

/// WESL source of `bevy_prism::sprite` (Phase 5 §4.3).
pub const SPRITE_WESL: &str = include_str!("wesl/sprite.wesl");

/// 2D templates (text with markers; see `prism_material::material2d` and `prism_material::sprite`).
///
/// Markers: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}` (WESL path of the user's module),
/// `{{GEN_MODULE}}` (`prism_generated::<name>`; in `fragment2d`, exports `params.flags: u32` with
/// the alpha mode in bits 0–1 and `params.alpha_cutoff: f32`) and, in `vertex2d`, the
/// `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}` sections.
pub mod templates2d {
    /// Vertex stage of a `SurfaceMaterial2d` (the one from Bevy's `mesh2d.wesl`, plus the
    /// user's optional `vertex2d()`).
    pub const VERTEX2D: &str = include_str!("wesl/templates/vertex2d.wesl.in");
    /// Fragment stage of a `SurfaceMaterial2d`: builds the `Surface2dInput`, calls
    /// `surface2d()` and applies alpha, tonemapping and sRGB like `color_material.wesl`.
    pub const FRAGMENT2D: &str = include_str!("wesl/templates/fragment2d.wesl.in");
    /// Fragment stage of a `SpriteSurface` (an extension of `SpriteMeshMaterial`): builds the
    /// `SpriteInput`, calls `sprite()` and applies tonemapping and sRGB like
    /// `sprite_material.wesl`.
    pub const SPRITE: &str = include_str!("wesl/templates/sprite.wesl.in");
}

/// Bevy WESL modules that the 2D templates import and that `bevy_sprite_render` loads through
/// the `AssetServer` (`mesh2d::bindings` only in `RenderStartup`, `load_mesh2d_bindings`): the
/// templates only enter `Assets<Shader>` after them, otherwise `ShaderCache` logs "unresolved
/// import" (prism-0cz.31).
pub const REQUIRED_2D_MODULES: &[&str] = &[
    "bevy_sprite_render::mesh2d::bindings",
    "bevy_sprite_render::mesh2d::functions",
    "bevy_sprite_render::mesh2d::vertex_output",
];

/// Like [`REQUIRED_2D_MODULES`], for the sprite template.
pub const REQUIRED_SPRITE_MODULES: &[&str] = &[
    "bevy_sprite_render::mesh2d::bindings",
    "bevy_sprite_render::mesh2d::vertex_output",
    "bevy_sprite_render::sprite_mesh::functions",
    "bevy_sprite_render::sprite_mesh::bindings",
];

/// Are the `names` modules (WESL paths `package::a::b`) in `Assets<Shader>`?
pub fn wesl_modules_present(
    shaders: &bevy::asset::Assets<bevy::shader::Shader>,
    names: &[&str],
) -> bool {
    use bevy::shader::ShaderImport;
    names.iter().all(|n| {
        shaders
            .iter()
            .any(|(_, s)| matches!(&s.import_path, ShaderImport::Custom(p) if p == n))
    })
}

/// Alpha mode in the `params.flags` of `fragment2d` (bits 0–1).
pub fn alpha_mode_flags(mode: AlphaMode2d) -> (u32, f32) {
    match mode {
        AlphaMode2d::Opaque => (0, 0.5),
        AlphaMode2d::Mask(c) => (1, c),
        AlphaMode2d::Blend => (2, 0.5),
    }
}

/// Appends `defs` to the vertex and fragment stages of a 2D pipeline.
pub fn push_defs_2d(descriptor: &mut RenderPipelineDescriptor, defs: &[ShaderDefVal]) {
    descriptor.vertex.shader_defs.extend(defs.iter().cloned());
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.extend(defs.iter().cloned());
    }
}

/// Replaces the 2D pipeline's label (Bevy uses `opaque_mesh2d_pipeline`/`transparent_..`) with
/// `label`, for Prism's pipeline counter and error attribution.
pub fn set_label_2d(descriptor: &mut RenderPipelineDescriptor, label: String) {
    descriptor.label = Some(label.into());
}

/// [`PhaseBatches`](crate::material::PhaseBatches) of the `Opaque2d` phase (opaque 2D main
/// pass) in `render_world`, like [`opaque_3d_batches`](crate::material::opaque_3d_batches).
pub fn opaque_2d_batches(render_world: &bevy::prelude::World) -> crate::material::PhaseBatches {
    use bevy::core_pipeline::core_2d::Opaque2d;
    use bevy::render::render_phase::ViewBinnedRenderPhases;
    let mut out = crate::material::PhaseBatches::default();
    let Some(phases) = render_world.get_resource::<ViewBinnedRenderPhases<Opaque2d>>() else {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_flags() {
        assert_eq!(alpha_mode_flags(AlphaMode2d::Opaque).0, 0);
        assert_eq!(alpha_mode_flags(AlphaMode2d::Mask(0.3)), (1, 0.3));
        assert_eq!(alpha_mode_flags(AlphaMode2d::Blend).0, 2);
        for t in [
            templates2d::VERTEX2D,
            templates2d::FRAGMENT2D,
            templates2d::SPRITE,
        ] {
            assert!(t.contains("{{USER_MODULE}}"));
        }
    }
}
