//! 2D (feature `2d`, `docs/phase-5-design.md` §4): os tipos do `bevy_sprite_render` usados pelo
//! `SurfaceMaterial2d` e pelo `SpriteSurface`, e as fontes WESL que importam o
//! `bevy_sprite_render` (só esta crate pode; `tests/boundary.rs`).
//!
//! - Reexports: [`Material2d`], [`Material2dKey`], [`Material2dPipeline`], [`Material2dPlugin`],
//!   [`MaterialExtension2d`], [`AlphaMode2d`] e [`SpriteMaterialPlugin`] (achados C7/C8).
//! - [`templates2d`]: os templates `vertex2d`, `fragment2d` (mesh 2D) e `sprite` (fragment de um
//!   `SpriteMaterial<M>`), com os marcadores `{{…}}` que o `prism_material` preenche.
//! - [`SPRITE_WESL`]: o módulo `bevy_prism::sprite` (`SpriteInput`, `sprite_texture`,
//!   `sprite_final`), que envolve as funções do `bevy_sprite_render::sprite_mesh::functions`.

pub use bevy::sprite_render::{
    AlphaMode2d, Material2d, Material2dKey, Material2dPipeline, Material2dPlugin,
    MaterialExtension2d, SpriteMaterialPlugin,
};

use crate::material::{RenderPipelineDescriptor, ShaderDefVal};

/// `@group` do material 2D no Bevy 0.20.1 (`MATERIAL_2D_BIND_GROUP_INDEX`; o def
/// `MATERIAL_BIND_GROUP` dos pipelines 2D vale isto).
pub const MATERIAL_2D_BIND_GROUP: u32 = 2;

/// Primeiro `@binding` livre para a extensão de um sprite (o `SpriteMeshMaterial` usa 0–2 e,
/// bindless, 10; C8).
pub const SPRITE_FIRST_BINDING: u32 = 100;

/// Caminho WESL do módulo `bevy_prism::sprite`.
pub const SPRITE_MODULE: &str = "bevy_prism::sprite";

/// Fonte WESL de `bevy_prism::sprite` (Fase 5 §4.3).
pub const SPRITE_WESL: &str = include_str!("wesl/sprite.wesl");

/// Templates 2D (texto com marcadores; ver `prism_material::material2d` e `prism_material::sprite`).
///
/// Marcadores: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}` (caminho WESL do módulo do usuário),
/// `{{GEN_MODULE}}` (`prism_generated::<nome>`; no `fragment2d`, exporta `params.flags: u32` com
/// o modo de alfa nos bits 0–1 e `params.alpha_cutoff: f32`) e, no `vertex2d`, as seções
/// `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}`.
pub mod templates2d {
    /// Vertex de um `SurfaceMaterial2d` (o do `mesh2d.wesl` do Bevy, com o `vertex2d()`
    /// opcional do usuário).
    pub const VERTEX2D: &str = include_str!("wesl/templates/vertex2d.wesl.in");
    /// Fragment de um `SurfaceMaterial2d`: monta o `Surface2dInput`, chama `surface2d()` e
    /// aplica alfa, tonemapping e sRGB como o `color_material.wesl`.
    pub const FRAGMENT2D: &str = include_str!("wesl/templates/fragment2d.wesl.in");
    /// Fragment de um `SpriteSurface` (extensão do `SpriteMeshMaterial`): monta o
    /// `SpriteInput`, chama `sprite()` e aplica tonemapping e sRGB como o `sprite_material.wesl`.
    pub const SPRITE: &str = include_str!("wesl/templates/sprite.wesl.in");
}

/// Módulos WESL do Bevy que os templates 2D importam e que o `bevy_sprite_render` carrega
/// pelo `AssetServer` (o `mesh2d::bindings` só no `RenderStartup`, `load_mesh2d_bindings`): os
/// templates só entram no `Assets<Shader>` depois deles, senão o `ShaderCache` loga "unresolved
/// import" (prism-0cz.31).
pub const REQUIRED_2D_MODULES: &[&str] = &[
    "bevy_sprite_render::mesh2d::bindings",
    "bevy_sprite_render::mesh2d::functions",
    "bevy_sprite_render::mesh2d::vertex_output",
];

/// Como [`REQUIRED_2D_MODULES`], para o template do sprite.
pub const REQUIRED_SPRITE_MODULES: &[&str] = &[
    "bevy_sprite_render::mesh2d::bindings",
    "bevy_sprite_render::mesh2d::vertex_output",
    "bevy_sprite_render::sprite_mesh::functions",
    "bevy_sprite_render::sprite_mesh::bindings",
];

/// Os módulos `names` (caminhos WESL `pacote::a::b`) estão no `Assets<Shader>`?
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

/// Modo de alfa no `params.flags` do `fragment2d` (bits 0–1).
pub fn alpha_mode_flags(mode: AlphaMode2d) -> (u32, f32) {
    match mode {
        AlphaMode2d::Opaque => (0, 0.5),
        AlphaMode2d::Mask(c) => (1, c),
        AlphaMode2d::Blend => (2, 0.5),
    }
}

/// Acrescenta `defs` ao vertex e ao fragment de um pipeline 2D.
pub fn push_defs_2d(descriptor: &mut RenderPipelineDescriptor, defs: &[ShaderDefVal]) {
    descriptor.vertex.shader_defs.extend(defs.iter().cloned());
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.extend(defs.iter().cloned());
    }
}

/// Troca o label do pipeline 2D (o Bevy usa `opaque_mesh2d_pipeline`/`transparent_..`) por
/// `label`, para o contador de pipelines e a atribuição de erros do Prism.
pub fn set_label_2d(descriptor: &mut RenderPipelineDescriptor, label: String) {
    descriptor.label = Some(label.into());
}

/// [`PhaseBatches`](crate::material::PhaseBatches) da fase `Opaque2d` (main pass 2D opaco) no
/// `render_world`, como o [`opaque_3d_batches`](crate::material::opaque_3d_batches).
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
