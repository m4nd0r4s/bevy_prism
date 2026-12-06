//! The inspector UI in Feathers (`docs/phase-4-design.md` §5.2–5.4): custom widgets
//! ([`widgets`], prism-sjr.21), panels ([`panels`], prism-sjr.14), the view-mode cycle with the
//! `bevy_dev_tools` overlay ([`view`], prism-sjr.31) and the error overlay
//! ([`overlay`], prism-sjr.15). The model and the commands live in `prism_inspector_core` (no UI).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_inspector::InspectorPlugin;
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, InspectorPlugin))
//!     .run();
//! // F12 opens/closes the inspector; F5 cycles the modes; F6/F7: NaN.
//! ```

#![warn(missing_docs)]
// Bevy queries with filters and `Option` are the norm in a UI crate.
#![allow(clippy::type_complexity)]

pub mod fonts;
pub mod overlay;
pub mod panels;
#[cfg(any(test, feature = "testing"))]
pub mod spikes;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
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

/// The complete inspector: Feathers (if missing), the model ([`InspectorCorePlugin`]), the widgets,
/// the panels, the mode cycle and the error overlay.
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        // The theme before Feathers: `FeathersCorePlugin` does `init_resource::<UiTheme>()` with an
        // empty theme (all magenta) if there is none.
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
