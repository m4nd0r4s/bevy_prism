//! Shortcuts to spawn Feathers controls (`bsn!` scenes) as children of an entity, from
//! plain `Commands` (the panels build the tree in Rust and only the controls in `bsn!`).

use bevy::feathers::controls::{
    ButtonVariant, FeathersButton, FeathersCheckbox, FeathersNumberInput, FeathersSlider,
    NumberInputPrecision, NumberInputValue,
};
use bevy::feathers::display::caption;
use bevy::prelude::*;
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
