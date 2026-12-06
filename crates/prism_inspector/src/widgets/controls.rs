//! Shortcuts to spawn Feathers controls (`bsn!` scenes) as children of an entity, from
//! plain `Commands` (the panels build the tree in Rust and only the controls in `bsn!`).

use bevy::feathers::controls::{
    ButtonVariant, FeathersButton, FeathersCheckbox, FeathersNumberInput, FeathersSelect,
    FeathersSlider, FeathersTextInput, FeathersTextInputContainer, NumberInputPrecision,
    NumberInputValue, OptionIndex, list_rows_from_strings,
};
use bevy::feathers::display::caption;
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui::Checked;
use bevy::ui_widgets::{SliderPrecision, SliderValue};

/// A `FeathersButton` with the text `label`, child of `parent`.
pub fn button<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    label: &str,
    primary: bool,
) -> EntityCommands<'a> {
    let l = label.to_string();
    let variant = if primary {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Normal
    };
    let mut e = commands.spawn_scene(bsn! {
        @FeathersButton {
            @caption: bsn! { @caption({l.clone()}) },
            @variant: {variant},
        }
    });
    e.insert(ChildOf(parent));
    e
}

/// A button of the kit's height: the density's hit target (Feathers' own buttons are 24 px
/// whatever the density). `primary` is the light accent with the dark label.
pub fn sized_button<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    label: &str,
    primary: bool,
    plain: bool,
    height: f32,
) -> EntityCommands<'a> {
    let mut e = if plain {
        plain_button(commands, parent, label)
    } else {
        button(commands, parent, label, primary)
    };
    let id = e.id();
    e.commands().queue(move |w: &mut World| {
        w.entity_mut(id).insert(KitButtonHeight(height));
    });
    e
}

/// The height a [`sized_button`] gets once its scene has spawned its `Node`.
#[derive(Component, Clone, Copy, Debug)]
pub struct KitButtonHeight(pub f32);

/// Applies [`KitButtonHeight`] (the scene sets the node after the entity exists).
pub(crate) fn size_buttons(mut buttons: Query<(&KitButtonHeight, &mut Node)>) {
    for (h, mut n) in &mut buttons {
        if n.height != Val::Px(h.0) {
            n.height = Val::Px(h.0);
            n.flex_shrink = 0.0;
            n.min_width = Val::Px(0.0);
        }
    }
}

/// A borderless `FeathersButton` (`ButtonVariant::Plain`) with the text `label`, child of
/// `parent`: the second button of a pair (`Save`, `Save as…`).
pub fn plain_button<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    label: &str,
) -> EntityCommands<'a> {
    let l = label.to_string();
    let mut e = commands.spawn_scene(bsn! {
        @FeathersButton {
            @caption: bsn! { @caption({l.clone()}) },
            @variant: {ButtonVariant::Plain},
        }
    });
    e.insert(ChildOf(parent));
    e
}

/// A `FeathersCheckbox` with `label`, checked or not, child of `parent`.
pub fn checkbox<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    label: &str,
    checked: bool,
) -> EntityCommands<'a> {
    let l = label.to_string();
    let mut e = commands.spawn_scene(bsn! {
        @FeathersCheckbox {
            @caption: bsn! { @caption({l.clone()}) },
        }
    });
    e.insert(ChildOf(parent));
    if checked {
        e.insert(Checked);
    }
    e
}

/// A `FeathersSlider` in `[min, max]` with `value`, child of `parent`.
pub fn slider<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    min: f32,
    max: f32,
    value: f32,
) -> EntityCommands<'a> {
    let mut e = commands.spawn_scene(bsn! {
        @FeathersSlider { @min: {min}, @max: {max} }
        SliderPrecision(3)
    });
    e.insert((ChildOf(parent), SliderValue(value)));
    e
}

/// A `FeathersNumberInput` with `value`, child of `parent`.
pub fn number<'a>(commands: &'a mut Commands, parent: Entity, value: f32) -> EntityCommands<'a> {
    let mut e = commands.spawn_scene(bsn! {
        @FeathersNumberInput
        NumberInputPrecision(3)
        Node { flex_grow: 1.0 }
    });
    e.insert((ChildOf(parent), NumberInputValue::F32(value)));
    e
}

/// A `FeathersSelect` (drop-down list) with `options`, `selected` marked, child of `parent`.
/// The change arrives as `ValueChange<Entity>` on the returned entity; read the chosen index
/// with [`selected_index`].
pub fn select<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    options: &[String],
    selected: usize,
) -> EntityCommands<'a> {
    let opts: Vec<String> = options.to_vec();
    let mut e = commands.spawn_scene(bsn! {
        @FeathersSelect {
            @options: {list_rows_from_strings(opts.clone(), Some(selected))},
        }
        Node { flex_grow: 1.0 }
    });
    e.insert(ChildOf(parent));
    e
}

/// The option index of the row a `ValueChange<Entity>` from a [`select`] points to.
pub fn selected_index(rows: &Query<&OptionIndex>, row: Entity) -> Option<usize> {
    rows.get(row).ok().map(|i| i.0)
}

/// A single-line text field (`FeathersTextInput` in its container) with `text`, child of
/// `parent`. Returns the **input** entity (the one with `EditableText`), whose value is read with
/// `EditableText::value`.
pub fn text_input(commands: &mut Commands, parent: Entity, text: &str) -> Entity {
    let container = commands
        .spawn_scene(bsn! { @FeathersTextInputContainer })
        .insert(ChildOf(parent))
        .id();
    let initial = text.to_string();
    commands
        .spawn_scene(bsn! { @FeathersTextInput })
        .insert(ChildOf(container))
        .queue(move |mut e: EntityWorldMut| {
            if let Some(mut t) = e.get_mut::<EditableText>() {
                t.editor_mut().set_text(&initial);
                t.queue_edit(TextEdit::TextEnd(false));
            }
        })
        .id()
}

// ---- the kit's constructors, next to the Feathers ones -----------------------------------------------
//
// `widgets::kit` is the primitive set of U2 (prism-az1.4); a panel that builds its controls through
// `widgets::controls` reaches both the Feathers wrappers above and the kit here. The Feathers
// parts of the kit (the color swatch and its popup) are `bsn!` scenes inside the kit; the rest are
// plain bundles, so that a widget's entities and observers are counted and shared (prism-az1.19).
pub use super::kit::{
    spawn_asset_field as asset_field, spawn_category as category, spawn_chip as chip,
    spawn_chip_button as chip_button, spawn_color_field as color_field,
    spawn_curve_field as curve_field, spawn_details_panel as details_panel,
    spawn_empty_state as empty_state, spawn_enum_field as enum_field,
    spawn_gradient_field as gradient_field, spawn_notes_field as notes_field,
    spawn_number_field as number_field, spawn_property_row as property_row,
    spawn_search_field as search_field, spawn_skeleton as skeleton, spawn_split_view as split_view,
    spawn_toggle_field as toggle_field, spawn_vector_field as vector_field,
};
