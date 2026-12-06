//! Shortcuts to spawn Feathers controls (`bsn!` scenes) as children of an entity, from
//! plain `Commands` (the panels build the tree in Rust and only the controls in `bsn!`).

use bevy::feathers::controls::{
    ButtonVariant, FeathersButton, FeathersCheckbox, FeathersNumberInput, FeathersSelect,
    FeathersSlider, FeathersTextInput, FeathersTextInputContainer, NumberInputPrecision,
    NumberInputValue, OptionIndex, list_rows_from_strings,
};
use bevy::feathers::display::caption;
use bevy::feathers::theme::InheritableThemeTextColor;
use bevy::feathers::tokens;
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
    if primary {
        // A primary button is a light accent with a dark label: Feathers starts every button with
        // the normal label color and only corrects it on the first hover.
        e.insert(InheritableThemeTextColor(tokens::BUTTON_PRIMARY_TEXT));
    }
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
