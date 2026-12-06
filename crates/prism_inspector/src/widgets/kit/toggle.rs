//! `ToggleField`: a switch for a boolean property (§5.1; a checkbox stays for lists and
//! multi-select). The 30 x 16 track is inside a hit area of at least the density's minimum.
//!
//! | Gesture | Pointer | Keyboard |
//! |---|---|---|
//! | Toggle | click | `Space` or `Enter` on the focused switch |
//! | Reset | `Backspace` over it, the reset arrow, the menu | `Backspace` or `Delete` |
//! | Copy, paste | `Cmd+C` and `Cmd+V` over it (`true`, `false`) | the same |
//!
//! The change is a [`ValueChange<bool>`] on the switch; the host writes the model and shows it
//! with [`ToggleField::sync`].

use std::borrow::Cow;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusedInput, InputFocus};
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::ValueChange;
use bevy::window::SystemCursorIcon;

use super::common::{KitClipboard, Modified, ResetValue, focusable, inert, set, tid};
use super::keys::{CopyValue, KitField, PasteValue};
use crate::theme::{Pillar, PrismTheme, token};

/// The track's width and height.
pub const TRACK: Vec2 = Vec2::new(30.0, 16.0);

/// A switch.
#[derive(Component, Clone, Debug)]
pub struct ToggleField {
    /// On or off.
    pub value: bool,
    /// What reset restores; none, no reset arrow.
    pub default: Option<bool>,
    /// The pillar whose accent is the "on" color.
    pub pillar: Pillar,
    track: Entity,
    thumb: Entity,
}

impl ToggleField {
    /// Shows `value` (what the model holds). Returns whether it changed.
    pub fn sync(&mut self, value: bool) -> bool {
        if self.value == value {
            return false;
        }
        self.value = value;
        true
    }

    /// Whether the value differs from its default.
    pub fn is_modified(&self) -> bool {
        self.default.is_some_and(|d| d != self.value)
    }
}

/// Spawns a switch under `parent`.
pub fn spawn_toggle_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    value: bool,
    default_value: Option<bool>,
    pillar: Pillar,
) -> Entity {
    let hit = theme.metrics().hit.max(TRACK.y);
    let root = commands
        .spawn((
            Node {
                width: Val::Px(TRACK.x + 8.0),
                height: Val::Px(hit),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            tid(id.into()),
            ChildOf(parent),
            Name::new("toggle"),
        ))
        .id();
    let track = commands
        .spawn((
            Node {
                width: Val::Px(TRACK.x),
                height: Val::Px(TRACK.y),
                border_radius: BorderRadius::all(Val::Px(TRACK.y / 2.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SWITCH_TRACK)),
            inert(),
            ChildOf(root),
        ))
        .id();
    let thumb = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(2.0),
                left: Val::Px(2.0),
                width: Val::Px(12.0),
                height: Val::Px(12.0),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::TEXT_SECONDARY)),
            inert(),
            ChildOf(track),
        ))
        .id();
    commands.entity(root).try_insert((
        ToggleField {
            value,
            default: default_value,
            pillar,
            track,
            thumb,
        },
        KitField,
    ));
    root
}

fn emit(commands: &mut Commands, source: Entity, value: bool) {
    commands.trigger(ValueChange {
        source,
        value,
        is_final: true,
    });
}

fn flip(commands: &mut Commands, root: Entity, t: &mut ToggleField) {
    t.value = !t.value;
    emit(commands, root, t.value);
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    mut toggles: Query<(&mut ToggleField, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok((mut t, disabled)) = toggles.get_mut(ev.entity) else {
        return;
    };
    ev.propagate(false);
    if !disabled {
        flip(&mut commands, ev.entity, &mut t);
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    mut toggles: Query<(&mut ToggleField, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok((mut t, disabled)) = toggles.get_mut(hop) else {
        return;
    };
    if disabled || ev.original_event_target() != hop || ev.input.state != ButtonState::Pressed {
        return;
    }
    if matches!(ev.input.logical_key, Key::Space | Key::Enter) {
        ev.propagate(false);
        flip(&mut commands, hop, &mut t);
    }
}

pub(super) fn on_reset(
    ev: On<ResetValue>,
    mut toggles: Query<&mut ToggleField>,
    mut commands: Commands,
) {
    let Ok(mut t) = toggles.get_mut(ev.entity) else {
        return;
    };
    if let Some(d) = t.default
        && d != t.value
    {
        t.value = d;
        emit(&mut commands, ev.entity, d);
    }
}

pub(super) fn on_copy(
    ev: On<CopyValue>,
    toggles: Query<&ToggleField>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    if let Ok(t) = toggles.get(ev.entity) {
        clip.copy(
            if t.value { "true" } else { "false" },
            system.as_deref_mut(),
        );
    }
}

pub(super) fn on_paste(
    ev: On<PasteValue>,
    mut toggles: Query<&mut ToggleField>,
    clip: Res<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok(mut t) = toggles.get_mut(ev.entity) else {
        return;
    };
    let Some(text) = clip.paste(system.as_deref_mut()) else {
        return;
    };
    let v = match text.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => true,
        "false" | "off" | "no" | "0" => false,
        _ => return,
    };
    if v != t.value {
        t.value = v;
        emit(&mut commands, ev.entity, v);
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    focus: Res<InputFocus>,
    toggles: Query<(
        Entity,
        &ToggleField,
        &Hovered,
        Has<InteractionDisabled>,
        Has<Modified>,
    )>,
    mut colors: Query<&mut BackgroundColor>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    let _ = &focus;
    for (root, t, hovered, disabled, modified) in &toggles {
        let on = t.value;
        let track = if on {
            if disabled {
                theme.color_a(t.pillar.accent(), 0.4)
            } else {
                theme.color(t.pillar.accent())
            }
        } else if hovered.get() && !disabled {
            theme.color(token::BORDER_STRONG)
        } else {
            theme.color(token::SWITCH_TRACK)
        };
        let thumb = if on {
            theme.color(token::TEXT_ON_ACCENT)
        } else {
            theme.color(token::TEXT_SECONDARY)
        };
        if let Ok(mut c) = colors.get_mut(t.track) {
            set(&mut c.0, track);
        }
        if let Ok(mut c) = colors.get_mut(t.thumb) {
            set(&mut c.0, thumb);
        }
        if let Ok(mut n) = nodes.get_mut(t.thumb) {
            set(&mut n.left, Val::Px(if on { TRACK.x - 14.0 } else { 2.0 }));
        }
        match (t.is_modified(), modified) {
            (true, false) => {
                commands.entity(root).try_insert(Modified);
            }
            (false, true) => {
                commands.entity(root).try_remove::<Modified>();
            }
            _ => {}
        }
    }
}
