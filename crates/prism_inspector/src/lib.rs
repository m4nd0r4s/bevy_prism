//! The inspector UI in Feathers (`docs/phase-4-design.md` §5.2–5.4): custom widgets
//! ([`widgets`], prism-sjr.21), panels ([`panels`], prism-sjr.14), the view-mode cycle with the
//! `bevy_dev_tools` overlay ([`view`], prism-sjr.31) and the error overlay
//! (as toasts, [`overlay`], prism-sjr.15), the design system ([`theme`]) and the `F9` UI debug overlay
//! ([`debug_ui`]). The model and the commands live in `prism_inspector_core` (no UI).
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

pub mod debug_ui;
pub mod fonts;
pub mod gallery;
pub mod gallery_kit;
pub mod mount;
pub mod overlay;
pub mod panels;
pub mod shell;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod theme;
pub mod view;
pub mod wake;
pub mod widgets;

use bevy::prelude::*;
use prism_inspector_core::InspectorCorePlugin;

pub use panels::{DetailsCommand, InspectorUi, InspectorUiCommand, Panel};
pub use view::{CurrentView, ViewCommand, ViewSelection};
pub use widgets::InspectorWidgetsPlugin;

/// The complete inspector: Feathers (if missing), the model ([`InspectorCorePlugin`]), the widgets,
/// the panels, the mode cycle and the error overlay.
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        // The design system (it adds Feathers, with our `UiTheme`, if they are missing).
        if !app.is_plugin_added::<theme::PrismThemePlugin>() {
            app.add_plugins(theme::PrismThemePlugin { persist: true });
        }
        if !app.is_plugin_added::<InspectorCorePlugin>() {
            app.add_plugins(InspectorCorePlugin);
        }
        app.add_plugins(InspectorWidgetsPlugin);
        view::build(app);
        panels::build(app);
        shell::build_plugin(app);
        shell::notify::build(app);
        overlay::build(app);
        wake::build(app);
        app.add_plugins(debug_ui::UiDebugPlugin);
        // The preview scenes are drawn on the theme's colors (prism-az1.31).
        app.add_systems(
            Update,
            sync_preview_style.run_if(resource_changed::<theme::PrismTheme>),
        );
    }
}

/// Copies the preview colors of the theme into `prism_inspector_core::PreviewStyle` (the core has
/// no UI and cannot read the theme).
fn sync_preview_style(
    theme: Res<theme::PrismTheme>,
    mut style: ResMut<prism_inspector_core::PreviewStyle>,
) {
    let bytes = |t: &bevy::feathers::theme::ThemeToken| {
        let c = theme.color(t).to_srgba();
        [
            (c.red * 255.0).round() as u8,
            (c.green * 255.0).round() as u8,
            (c.blue * 255.0).round() as u8,
        ]
    };
    use theme::token;
    *style = prism_inspector_core::PreviewStyle {
        clear: theme.color(token::PREVIEW_BG),
        light: theme.color(token::PREVIEW_BG_LIGHT),
        checker: [
            bytes(&token::PREVIEW_CHECKER_A),
            bytes(&token::PREVIEW_CHECKER_B),
        ],
        gradient: [
            bytes(&token::PREVIEW_GRADIENT_TOP),
            bytes(&token::PREVIEW_GRADIENT_BOTTOM),
        ],
    };
}
