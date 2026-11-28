//! Camada de linguagem do Prism: módulos WESL gerados, reflection (naga), biblioteca
//! `bevy_prism::*` e mapeamento de erros. Ver `docs/phase-1-design.md` §3.
//!
//! - [`GeneratedModules`]: registro dos módulos WESL gerados a partir do Rust.
//! - [`reflect`]: compõe um shader como o Bevy (mesmo `ShaderResolver`, mesmas opções) e extrai
//!   bindings, entry points, overrides e layouts de structs com o naga.
//! - [`ShaderDiagnostic`]: erros no formato do rustc, com arquivo:linha:coluna do `.wesl`
//!   original (mapeamento por declaração do spike H).
//! - [`validate_binding`]: validação Rust↔shader de um binding.
//! - [`library`]: a biblioteca WESL `bevy_prism::{math, random, color, noise, sdf, uv}`.
//! - [`ShaderWatch`]: observa shaders, mantém a reflection em cache e emite [`ShaderError`],
//!   inclusive para imports de módulos inexistentes.
//! - [`ShaderGate`]: portão de validação com rollback no hot reload (Fase 4 §3.2): um shader
//!   inválido nunca chega ao `PipelineCache`.

#![warn(missing_docs)]
// O contrato (§3) usa `ShaderDiagnostic` como tipo de erro; ele é grande, mas os caminhos de
// erro são frios (composição/validação de shader), então não vale encaixotar.
#![allow(clippy::result_large_err)]

pub mod defs;
pub mod diagnostic;
pub mod gate;
pub mod library;
pub mod modules;
pub mod reflection;
pub mod struct_layout;
pub mod validate;
pub mod watch;

pub use defs::{ShaderDefSource, shader_def_name};
pub use diagnostic::{
    ShaderDiagnostic, ShaderError, ShaderSeverity, SourceLocation, did_you_mean, edit_distance,
};
pub use gate::{GatePreview, GateReport, GateStats, GateValidator, ShaderGate, ShaderGateSystems};
pub use modules::{
    GeneratedModules, GeneratedModulesAppExt, PrismShaderSettings, module_asset_path,
};
pub use prism_bevy_compat::shader::ShaderDefVal;
pub use reflection::{
    BINDING_MISMATCH, BindingInfo, BindingKind, Dim, EntryPointInfo, MISSING_IMPORT, MemberInfo,
    OverrideInfo, ReflectOptions, SampleKind, ShaderReflection, Stage, StorageAccess, StructInfo,
    reflect, reflect_composition, reflect_with,
};
pub use struct_layout::struct_members_wgsl;
pub use validate::{ExpectedBinding, ExpectedKind, validate_binding};
pub use watch::{ShaderWatch, ShaderWatchAppExt, WatchStatus, check_watched_shaders};

use bevy::prelude::*;

/// Plugin da camada de shader do Prism.
///
/// Adiciona [`GeneratedModules`], [`PrismShaderSettings`] (aplicando o `mirror_dir` ao registro,
/// inclusive quando muda em runtime), [`ShaderWatch`], o [`ShaderGate`] e a mensagem
/// [`ShaderError`].
pub struct PrismShaderPlugin;

impl Plugin for PrismShaderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GeneratedModules>()
            .init_resource::<PrismShaderSettings>()
            .init_resource::<ShaderWatch>()
            .add_message::<ShaderError>()
            .add_systems(PreUpdate, apply_shader_settings)
            .configure_sets(
                PostUpdate,
                ShaderGateSystems.after(bevy::asset::AssetEventSystems),
            )
            .add_systems(
                PostUpdate,
                (
                    gate::gate_shader_changes.in_set(ShaderGateSystems),
                    check_watched_shaders.after(ShaderGateSystems),
                ),
            );
        gate::install(app);
        apply_settings(app.world_mut());
        library::register_library(app);
    }
}

fn apply_settings(world: &mut World) {
    let dir = world.resource::<PrismShaderSettings>().mirror_dir.clone();
    let mut modules = world.resource_mut::<GeneratedModules>();
    if modules.mirror_dir() != dir.as_deref() {
        modules.set_mirror_dir(dir);
        modules.sync_mirror();
    }
}

/// Aplica mudanças de [`PrismShaderSettings`] ao [`GeneratedModules`].
fn apply_shader_settings(
    settings: Res<PrismShaderSettings>,
    mut modules: ResMut<GeneratedModules>,
) {
    if settings.is_changed() && modules.mirror_dir() != settings.mirror_dir.as_deref() {
        modules.set_mirror_dir(settings.mirror_dir.clone());
        modules.sync_mirror();
    }
}
