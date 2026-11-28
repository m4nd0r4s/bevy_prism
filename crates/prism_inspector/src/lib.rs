//! UI do inspector em Feathers (`docs/phase-4-design.md` §5.2–5.4): widgets próprios
//! ([`widgets`], prism-sjr.21), painéis ([`panels`], prism-sjr.14), o ciclo de modos de
//! visualização com o overlay do `bevy_dev_tools` ([`view`], prism-sjr.31) e o overlay de erros
//! ([`overlay`], prism-sjr.15). O modelo e os comandos são do `prism_inspector_core` (sem UI).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_inspector::InspectorPlugin;
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, InspectorPlugin))
//!     .run();
//! // F12 abre/fecha o inspector; F5 cicla os modos; F6/F7: NaN.
//! ```

#![warn(missing_docs)]
// Queries do Bevy com filtros e `Option` são a regra numa crate de UI.
#![allow(clippy::type_complexity)]

pub mod overlay;
pub mod panels;
pub mod view;
pub mod widgets;

use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::prelude::*;
use prism_inspector_core::InspectorCorePlugin;

pub use panels::{InspectorUi, InspectorUiCommand, Panel};
pub use view::{CurrentView, ViewCommand, ViewSelection};
pub use widgets::InspectorWidgetsPlugin;

/// O inspector completo: Feathers (se faltar), o modelo ([`InspectorCorePlugin`]), os widgets,
/// os painéis, o ciclo de modos e o overlay de erros.
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        // O tema antes do Feathers: o `FeathersCorePlugin` faz `init_resource::<UiTheme>()` com um
        // tema vazio (tudo magenta) se não houver um.
        if !app.world().contains_resource::<UiTheme>() {
            app.insert_resource(UiTheme(create_dark_theme()));
        }
        if !app.is_plugin_added::<bevy::feathers::FeathersCorePlugin>() {
            app.add_plugins(FeathersPlugins);
        }
        if !app.is_plugin_added::<InspectorCorePlugin>() {
            app.add_plugins(InspectorCorePlugin);
        }
        app.add_plugins(InspectorWidgetsPlugin);
        view::build(app);
        panels::build(app);
        overlay::build(app);
    }
}
