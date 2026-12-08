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

pub mod button;
pub mod chip;
pub mod choice;
pub mod color;
pub mod common;
pub mod details;
pub mod ellipsis;
pub mod expr;
pub mod item_list;
pub mod keys;
pub mod menu;
pub mod notes;
pub mod number;
pub mod row;
pub mod search;
pub mod split;
pub mod state;
pub mod thumb;
pub mod toast;
pub mod toggle;
pub mod tooltip;
pub mod vector;

use bevy::prelude::*;

pub use button::{ButtonKind, KitButton, spawn_button};
pub use chip::{Chip, ChipButton, ChipTone, spawn_chip, spawn_chip_button};
pub use choice::{EnumField, EnumSpec, open_dropdown, spawn_enum_field};
pub use color::{ColorDragSource, ColorField, EyedropperRequested, spawn_color_field};
pub use common::{FieldError, KitClipboard, Look, Modified, ResetValue};
pub use details::{
    CategorySpec, DetailsPanel, DetailsSpec, Filter, RowKey, RowSpec, spawn_details_panel,
};
pub use ellipsis::Ellipsis;
pub use item_list::{HEADER, ItemChip, ItemList, ItemPicked, ItemRow, spawn_item_list};
pub use keys::{CopyValue, KitField, PasteValue};
pub use menu::{
    ContextMenu, MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec, close_all, open_menu,
};

/// Whether any context menu or dropdown is open.
pub fn menu_is_open(world: &World) -> bool {
    menu::is_open_in(world)
}
pub use notes::{NotesChanged, NotesField, spawn_notes_field};
pub use number::{NumberField, NumberSpec, spawn_number_field};
pub use row::{
    Category, CategoryToggled, PropertyRow, RowAction, RowInit, ValueSource, spawn_category,
    spawn_property_row,
};
pub use search::{SearchChanged, SearchField, spawn_search_field};
pub use split::{Axis, SplitChanged, SplitHandle, SplitParts, spawn_split_view};
pub use state::{EmptyAction, Skeleton, spawn_empty_state, spawn_skeleton};
pub use thumb::{
    OpenEditor, RevealRequested, spawn_asset_field, spawn_curve_field, spawn_gradient_field,
};
pub use toast::{
    Severity, ShowToast, ToastAction, ToastAnchor, ToastDone, ToastPolicy, Toasts, dismiss_key,
};
pub use toggle::{ToggleField, spawn_toggle_field};
pub use tooltip::{Tooltip, TooltipState};
pub use vector::{VectorField, spawn_vector_field};

/// Whether the kit's per-frame systems run (prism-az1.37, §7.1 "every UI system behind a run
/// condition"). It is on by default, so a window that only uses the kit (the gallery, a test) is
/// unaffected; the inspector shell turns it off while it is closed and nothing waits (no toast,
/// no popup), so a closed inspector pays one resource read per system and no more. Observers are
/// not affected: they only run when an event arrives.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitGate(pub bool);

impl Default for KitGate {
    fn default() -> Self {
        Self(true)
    }
}

fn kit_enabled(gate: Res<KitGate>) -> bool {
    gate.0
}

/// Registers the kit's observers and systems. Requires the design system (it adds it if missing).
pub struct KitPlugin;

impl Plugin for KitPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::theme::PrismThemePlugin>() {
            app.add_plugins(crate::theme::PrismThemePlugin::default());
        }
        app.init_resource::<KitClipboard>()
            .init_resource::<KitGate>()
            .init_resource::<toast::ToastAnchor>()
            .init_resource::<toast::ToastPolicy>()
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
            // ToggleField, Chip, EnumField, VectorField, ColorField, SearchField.
            .add_observer(toggle::on_click)
            .add_observer(toggle::on_key)
            .add_observer(toggle::on_reset)
            .add_observer(toggle::on_copy)
            .add_observer(toggle::on_paste)
            .add_observer(button::on_click)
            .add_observer(button::on_key)
            .add_observer(chip::on_click)
            .add_observer(chip::on_key)
            .add_observer(choice::on_click)
            .add_observer(choice::on_key)
            .add_observer(choice::on_menu_chosen)
            .add_observer(choice::on_reset)
            .add_observer(choice::on_copy)
            .add_observer(choice::on_paste)
            .add_observer(vector::on_part_change)
            .add_observer(vector::on_link_click)
            .add_observer(vector::on_link_key)
            .add_observer(vector::on_reset)
            .add_observer(vector::on_copy)
            .add_observer(vector::on_paste)
            .add_observer(color::on_popup_change)
            .add_observer(color::on_channel_change)
            .add_observer(color::on_linear_toggle)
            .add_observer(color::on_hex_click)
            .add_observer(color::on_hex_key)
            .add_observer(color::on_hex_focus_lost)
            .add_observer(color::on_eyedropper_click)
            .add_observer(color::on_eyedropper_key)
            .add_observer(color::on_drop)
            .add_observer(color::on_reset)
            .add_observer(color::on_copy)
            .add_observer(color::on_paste)
            .add_observer(search::on_press)
            .add_observer(search::on_clear_click)
            .add_observer(search::on_key)
            // Context menus and dropdown lists.
            .add_observer(menu::on_secondary_press)
            .add_observer(menu::on_menu_key)
            .add_observer(menu::on_scrim_press)
            .add_observer(menu::on_row_over)
            .add_observer(menu::on_row_click)
            .add_observer(menu::on_menu_navigation)
            .add_observer(menu::on_search_arrows)
            // Toasts.
            .init_resource::<toast::Toasts>()
            .init_resource::<tooltip::TooltipState>()
            .add_observer(toast::on_show)
            .add_observer(toast::on_done)
            .add_observer(toast::on_click)
            .add_observer(toast::on_key)
            // Split views.
            .add_observer(split::on_drag_start)
            .add_observer(split::on_drag)
            .add_observer(split::on_drag_end)
            .add_observer(split::on_double_click)
            .add_observer(split::on_key)
            .add_observer(thumb::on_click)
            .add_observer(thumb::on_key)
            // Rows, categories and the Details panel.
            .add_observer(row::on_reset_click)
            .add_observer(row::on_reset_key)
            .add_observer(row::on_menu_chosen)
            .add_observer(row::on_header_click)
            .add_observer(row::on_header_key)
            .add_observer(row::on_reset_category)
            .add_observer(item_list::on_search)
            .add_observer(item_list::on_chip)
            .add_observer(item_list::on_click)
            .add_observer(item_list::on_key)
            .add_observer(item_list::on_scroll)
            .add_observer(details::on_search)
            .add_observer(details::on_filter)
            .add_observer(details::on_row_action)
            .add_observer(details::on_category_toggled)
            .add_systems(
                Update,
                (
                    keys::hover_keys,
                    details::slash_focuses_search,
                    tooltip::drive,
                    toast::drive,
                    toast::sweep,
                    state::animate,
                    menu::filter_search,
                    details::rebuild,
                    item_list::update,
                    ellipsis::fit,
                    crate::widgets::controls::size_buttons,
                    row::apply_disabled,
                    color::fit_swatches,
                    toast::place_host.run_if(resource_changed::<toast::ToastAnchor>),
                )
                    .in_set(crate::shell::UiSpan::Systems)
                    .run_if(kit_enabled),
            )
            .add_systems(
                PostUpdate,
                (
                    number::style,
                    number::scrub_readout,
                    toggle::style,
                    chip::style,
                    button::style,
                    choice::style,
                    vector::style,
                    color::style,
                    search::style,
                    notes::style,
                    split::style,
                    toast::style,
                    thumb::style,
                    item_list::style,
                    row::style_rows,
                    row::style_categories,
                )
                    .before(bevy::ui::UiSystems::Prepare)
                    .run_if(kit_enabled),
            )
            .add_systems(Update, vector::push_to_parts.run_if(kit_enabled));
    }
}
