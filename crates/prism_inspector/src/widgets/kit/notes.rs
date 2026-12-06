//! `NotesField`: a **multi-line** text field (prism-az1.20; the sticky notes of U8, M6, and any
//! comment or description in a panel). One entity: an `EditableText` with `allow_newlines`, so
//! `Enter` splits the line, `Shift` + arrows select, a double click selects a word and a drag
//! selects across lines (spike (d), `docs/spikes/ux.md`, which also showed it working under the
//! canvas's scale).
//!
//! The two things a text widget needs to work at all, both found by that spike: a **`TabIndex`**
//! (a press focuses a text input only if it has one) and a **`TextCursorStyle`** (the caret and
//! the selection draw only if it has one). `Esc` leaves the field (one level out). Every edit
//! triggers [`NotesChanged`] with the whole text.

use std::borrow::Cow;

use bevy::feathers::focus::FocusIndicator;
use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::cursor::EntityCursor;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle, TextEdit};
use bevy::ui_widgets::TextInput;
use bevy::window::SystemCursorIcon;

use super::common::{FIELD_RADIUS, set, tid};
use crate::theme::{PrismTheme, TextRole, token};

/// The text of a notes field changed.
#[derive(EntityEvent, Clone, Debug)]
pub struct NotesChanged {
    /// The field.
    #[event_target]
    pub entity: Entity,
    /// The whole text now.
    pub text: String,
}

/// A multi-line text field.
#[derive(Component, Clone, Debug)]
pub struct NotesField {
    /// The text as of the last frame.
    pub text: String,
}

/// Spawns a notes field of `lines` visible lines under `parent`.
pub fn spawn_notes_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    text: &str,
    lines: f32,
) -> Entity {
    commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS)),
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            BorderColor::all(Color::NONE),
            TextInput,
            EditableText {
                visible_lines: Some(lines),
                allow_newlines: true,
                ..EditableText::new(text)
            },
            TabIndex(0),
            FocusIndicator,
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextCursorStyle {
                color: theme.color(token::ACCENT_GRAPH),
                selection_color: theme.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            EntityCursor::System(SystemCursorIcon::Text),
            NotesField {
                text: text.to_string(),
            },
            tid(id.into()),
            ChildOf(parent),
            Name::new("notes field"),
        ))
        .id()
}

/// Replaces the text of a notes field (the host's model changed).
pub fn set_notes_text(world: &mut World, field: Entity, text: &str) {
    if let Some(mut e) = world.get_mut::<EditableText>(field) {
        e.queue_edit(TextEdit::SelectAll);
        e.queue_edit(TextEdit::Insert(text.into()));
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    focus: Res<InputFocus>,
    mut fields: Query<(
        Entity,
        &mut NotesField,
        &EditableText,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
    mut commands: Commands,
) {
    for (e, mut f, t, mut bg, mut border) in &mut fields {
        let current = t.value().to_string();
        if current != f.text {
            f.text.clone_from(&current);
            commands.trigger(NotesChanged {
                entity: e,
                text: current,
            });
        }
        let focused = focus.get() == Some(e);
        set(
            &mut bg.0,
            theme.color(if focused {
                token::FIELD_BG_EDIT
            } else {
                token::FIELD_BG
            }),
        );
        set(
            &mut *border,
            BorderColor::all(if focused {
                theme.color(token::ACCENT_GRAPH)
            } else {
                Color::NONE
            }),
        );
    }
}
