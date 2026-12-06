//! The keys every kit field answers the same way (§6.4): `Backspace` or `Delete` resets, `Cmd+C`
//! copies the value, `Cmd+V` pastes one (`Cmd+Alt+C` and `Cmd+Alt+V` for a whole vector). They
//! work on the field with the keyboard focus and, for a pointer user, on the **hovered** field
//! when nothing is being typed.
//!
//! The fields themselves implement what the events mean ([`ResetValue`], [`CopyValue`],
//! [`PasteValue`]); this module only decides which field is addressed.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusedInput, InputFocus};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;

use super::common::{Mods, ResetValue};

/// A value-bearing kit field: the generic keys address it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct KitField;

/// "Copy the value as text" to the clipboard. `whole` (with `Alt`) copies the whole vector a
/// component belongs to.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct CopyValue {
    /// The field.
    #[event_target]
    pub entity: Entity,
    /// Copy the parent vector, not the component.
    pub whole: bool,
}

/// "Paste the clipboard as a value".
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct PasteValue {
    /// The field.
    #[event_target]
    pub entity: Entity,
    /// Paste into the parent vector, not the component.
    pub whole: bool,
}

fn send(commands: &mut Commands, field: Entity, key: &Key, mods: Mods) -> bool {
    match key {
        Key::Backspace | Key::Delete if !mods.command => {
            commands.trigger(ResetValue { entity: field });
            true
        }
        Key::Character(c) if mods.command && c.eq_ignore_ascii_case("c") => {
            commands.trigger(CopyValue {
                entity: field,
                whole: mods.alt,
            });
            true
        }
        Key::Character(c) if mods.command && c.eq_ignore_ascii_case("v") => {
            commands.trigger(PasteValue {
                entity: field,
                whole: mods.alt,
            });
            true
        }
        _ => false,
    }
}

/// The generic keys on the focused field (the key came from the field itself, not from the text
/// input of an edit inside it).
pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    fields: Query<Has<InteractionDisabled>, With<KitField>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(disabled) = fields.get(hop) else {
        return;
    };
    if disabled || ev.original_event_target() != hop || ev.input.state != ButtonState::Pressed {
        return;
    }
    if send(
        &mut commands,
        hop,
        &ev.input.logical_key.clone(),
        Mods::read(&keys),
    ) {
        ev.propagate(false);
    }
}

/// The generic keys on the **hovered** field, for a pointer user: nothing may be focused that
/// takes text, and the focused field (if any) is the one the observer above answers.
#[allow(clippy::too_many_arguments)]
pub(super) fn hover_keys(
    mut input: MessageReader<KeyboardInput>,
    hover: Res<HoverMap>,
    focus: Res<InputFocus>,
    keys: Res<ButtonInput<KeyCode>>,
    fields: Query<Has<InteractionDisabled>, With<KitField>>,
    parents: Query<&ChildOf>,
    typing: Query<(), With<EditableText>>,
    mut commands: Commands,
) {
    let events: Vec<KeyboardInput> = input.read().cloned().collect();
    if events.is_empty() {
        return;
    }
    if focus.get().is_some_and(|f| typing.contains(f)) {
        return;
    }
    let Some(hits) = hover.get(&PointerId::Mouse) else {
        return;
    };
    // The nearest field above the entity under the pointer.
    let mut target = None;
    'hits: for hit in hits.keys() {
        let mut e = *hit;
        loop {
            if fields.contains(e) {
                target = Some(e);
                break 'hits;
            }
            match parents.get(e) {
                Ok(p) => e = p.parent(),
                Err(_) => break,
            }
        }
    }
    let Some(field) = target else {
        return;
    };
    if focus.get() == Some(field) || fields.get(field).unwrap_or(true) {
        return;
    }
    let mods = Mods::read(&keys);
    for ev in events {
        if ev.state == ButtonState::Pressed {
            send(&mut commands, field, &ev.logical_key, mods);
        }
    }
}
