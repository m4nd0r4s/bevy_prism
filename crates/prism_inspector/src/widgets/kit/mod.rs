//! `widgets::kit`: the primitives of the Details control set and of the shell
//! (`docs/ux-overhaul-proposal.md` §3.4 to §3.6, §5.1, §6; session U2, prism-az1.4).
//!
//! | Primitive | What |
//! |---|---|
//! | [`number`] | `NumberField`: scrub, click to type, expressions, reset: the §6.4 contract, once |
//! | [`expr`] | the typed-expression language (`2*pi`, `90deg`, `50%`, `0.5 + prev`, `0.18ms`) |
//! | [`keys`] | the keys every field answers (reset, copy, paste), on the focused and the hovered field |
//!
//! Every interactive widget carries a `TestId` (the `testing` feature), a `TabIndex` and a
//! `FocusIndicator`; every observer is **global and keyed on a component**, none per instance (an
//! observer is an entity, and the budgets of §7.1 count entities).

pub mod common;
pub mod expr;
pub mod keys;
pub mod number;

use bevy::prelude::*;

pub use common::{FieldError, KitClipboard, Modified, ResetValue};
pub use keys::{CopyValue, KitField, PasteValue};
pub use number::{NumberField, NumberSpec, spawn_number_field};

/// Registers the kit's observers and systems. Requires the design system (it adds it if missing).
pub struct KitPlugin;

impl Plugin for KitPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::theme::PrismThemePlugin>() {
            app.add_plugins(crate::theme::PrismThemePlugin::default());
        }
        app.init_resource::<KitClipboard>()
            // NumberField: one observer per event for every field in the world.
            .add_observer(number::on_press)
            .add_observer(number::on_drag)
            .add_observer(number::on_drag_end)
            .add_observer(number::on_click)
            .add_observer(number::on_scroll)
            .add_observer(number::on_reset)
            .add_observer(number::on_copy)
            .add_observer(number::on_paste)
            .add_observer(number::on_key)
            .add_observer(number::on_text_key)
            .add_observer(number::on_focus_lost)
            // The generic keys.
            .add_observer(keys::on_key)
            .add_systems(Update, keys::hover_keys)
            .add_systems(
                PostUpdate,
                number::style.before(bevy::ui::UiSystems::Prepare),
            );
    }
}
