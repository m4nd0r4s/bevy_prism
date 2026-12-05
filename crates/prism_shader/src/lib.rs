//! Prism's language layer: generated WESL modules, reflection (naga), the `bevy_prism::*`
//! library and error mapping. See `docs/phase-1-design.md` §3.
//!
//! - [`GeneratedModules`]: registry of the WESL modules generated from Rust.
//! - [`reflect`]: composes a shader the way Bevy does (same `ShaderResolver`, same options) and
//!   extracts bindings, entry points, overrides and struct layouts with naga.
//! - [`ShaderDiagnostic`]: errors in rustc format, with file:line:column of the original `.wesl`
//!   (per-declaration mapping from spike H).
//! - [`validate_binding`]: Rust↔shader validation of a binding.
//! - [`library`]: the WESL library `bevy_prism::{math, random, color, noise, sdf, uv}`.
//! - [`ShaderWatch`]: watches shaders, keeps the reflection cached and emits [`ShaderError`],
//!   including for imports of nonexistent modules.
//! - [`GeneratedShaders`] and [`drop_noop_shader_events`]: a generated shader (`.pgraph`) whose text
//!   did not change rebuilds no pipeline (prism-c9z.26).
//! - [`ShaderGate`]: validation gate with rollback on hot reload (Phase 4 §3.2): an invalid
//!   shader never reaches the `PipelineCache`.

#![warn(missing_docs)]
// The contract (§3) uses `ShaderDiagnostic` as the error type; it is large, but the error paths
// are cold (shader composition/validation), so boxing is not worth it.
#![allow(clippy::result_large_err)]

pub mod defs;
pub mod diagnostic;
pub mod gate;
pub mod library;
pub mod modules;
pub mod noop;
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
    GeneratedModules, GeneratedModulesAppExt, NodeSidecars, PrismShaderSettings,
    module_asset_path,
};
pub use noop::{GeneratedShaders, NoopGuardStats, drop_noop_shader_events};
pub use prism_bevy_compat::shader::{ShaderDefVal, source_text as shader_source_text};
pub use reflection::{
    BINDING_MISMATCH, BindingInfo, BindingKind, Dim, EntryPointInfo, MISSING_IMPORT, MemberInfo,
    OverrideInfo, ReflectOptions, SampleKind, ShaderReflection, Stage, StorageAccess, StructInfo,
    reflect, reflect_composition, reflect_with,
};
pub use struct_layout::struct_members_wgsl;
pub use validate::{ExpectedBinding, ExpectedKind, validate_binding};
pub use watch::{ShaderWatch, ShaderWatchAppExt, WatchStatus, check_watched_shaders};

use bevy::prelude::*;

/// Prism's shader layer plugin.
///
/// Adds [`GeneratedModules`], [`PrismShaderSettings`] (applying `mirror_dir` to the registry,
/// including when it changes at runtime), [`ShaderWatch`], the [`ShaderGate`] and the
/// [`ShaderError`] message.
pub struct PrismShaderPlugin;

impl Plugin for PrismShaderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GeneratedModules>()
            .init_resource::<GeneratedShaders>()
            .init_resource::<NoopGuardStats>()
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
                    // Before the gate and the render world's extraction read the events.
                    drop_noop_shader_events
                        .after(bevy::asset::AssetEventSystems)
                        .before(ShaderGateSystems)
                        .run_if(resource_exists::<Messages<AssetEvent<Shader>>>),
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

/// Applies [`PrismShaderSettings`] changes to [`GeneratedModules`].
fn apply_shader_settings(
    settings: Res<PrismShaderSettings>,
    mut modules: ResMut<GeneratedModules>,
) {
    if settings.is_changed() && modules.mirror_dir() != settings.mirror_dir.as_deref() {
        modules.set_mirror_dir(settings.mirror_dir.clone());
        modules.sync_mirror();
    }
}
