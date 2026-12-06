//! `SearchField`: a search-style text field (§5.1, §3.3) with a magnifier, a placeholder, an `esc`
//! pill while it has the focus and a clear button when it holds text.
//!
//! | Gesture | Pointer | Keyboard |
//! |---|---|---|
//! | Focus | click anywhere on the field | `Tab`, or `/` where a panel binds it |
//! | Clear | the clear button | `Esc` clears the text; with no text, `Esc` blurs (one level out) |
//!
//! Every edit triggers [`SearchChanged`] on the field with the whole text. Entities: the box, the
//! magnifier, the input, the placeholder, the `esc` pill and the clear button (6).

use std::borrow::Cow;

use bevy::feathers::focus::FocusWithinIndicator;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::{PointerClick, PointerPress};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle, TextEdit};
use bevy::ui_widgets::TextInput;
use bevy::window::SystemCursorIcon;

use super::common::{FIELD_RADIUS, Look, inert, set, tid};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{PrismTheme, TextRole, token};

/// The text of a search field changed.
#[derive(EntityEvent, Clone, Debug)]
pub struct SearchChanged {
    /// The field.
    #[event_target]
    pub entity: Entity,
    /// The whole text now.
    pub text: String,
}

/// A search field.
#[derive(Component, Clone, Debug)]
pub struct SearchField {
    /// The `EditableText`.
    pub input: Entity,
    placeholder: Entity,
    kbd: Entity,
    clear: Entity,
    last: String,
    /// `/` focuses this field: an idle empty field shows the key (`esc` while it has the focus).
    pub slash: bool,
}

/// Marks the clear button.
#[derive(Component, Clone, Copy, Debug)]
pub struct SearchClear {
    field: Entity,
}

impl SearchField {
    /// The text the field holds, as of the last frame.
    pub fn text(&self) -> &str {
        &self.last
    }
}

/// Spawns a search field under `parent`.
pub fn spawn_search_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    placeholder: &str,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let h = theme.metrics().field + 2.0;
    let root = commands
        .spawn((
            Node {
                height: Val::Px(h),
                flex_grow: 1.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(7.0),
                padding: UiRect::axes(Val::Px(9.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS + 2.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            BorderColor::all(Color::NONE),
            BoxShadow::default(),
            FocusWithinIndicator,
            EntityCursor::System(SystemCursorIcon::Text),
            tid(format!("{id}.box")),
            ChildOf(parent),
            Name::new("search field"),
        ))
        .id();
    commands.spawn((
        Text::new(Icon::Search.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_SECONDARY)),
        inert(),
        ChildOf(root),
    ));
    let input = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            TextInput,
            EditableText::new(""),
            TabIndex(0),
            theme.text(TextRole::Small),
            LineHeight::Px(h - 2.0),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            TextCursorStyle {
                color: theme.color(token::ACCENT_GRAPH),
                selection_color: theme.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            EntityCursor::System(SystemCursorIcon::Text),
            tid(id.clone()),
            ChildOf(root),
        ))
        .id();
    let ph = commands
        .spawn((
            Text::new(placeholder),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(9.0 + 14.0 + 7.0),
                ..default()
            },
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(root),
        ))
        .id();
    let kbd = commands
        .spawn((
            Text::new("esc"),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            Node {
                display: Display::None,
                padding: UiRect::axes(Val::Px(5.0), Val::Px(0.0)),
                border: UiRect {
                    left: Val::Px(1.0),
                    right: Val::Px(1.0),
                    top: Val::Px(1.0),
                    bottom: Val::Px(2.0),
                },
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::KBD_BG)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            inert(),
            ChildOf(root),
        ))
        .id();
    let clear = commands
        .spawn((
            Text::new(Icon::Close.glyph().to_string()),
            theme.icon(14.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_SECONDARY)),
            Node {
                display: Display::None,
                padding: UiRect::all(Val::Px(4.0)),
                ..default()
            },
            EntityCursor::System(SystemCursorIcon::Pointer),
            SearchClear { field: root },
            tid(format!("{id}.clear")),
            ChildOf(root),
        ))
        .id();
    commands.entity(root).try_insert(SearchField {
        input,
        placeholder: ph,
        kbd,
        clear,
        last: String::new(),
        slash: false,
    });
    root
}

/// Replaces the text of a search field (and triggers [`SearchChanged`] on the next frame).
pub fn set_text(world: &mut World, field: Entity, text: &str) {
    let Some(input) = world.get::<SearchField>(field).map(|f| f.input) else {
        return;
    };
    if let Some(mut e) = world.get_mut::<EditableText>(input) {
        e.editor_mut().set_text(text);
        e.queue_edit(TextEdit::TextEnd(false));
    }
}

/// Focuses the input of a search field.
pub fn focus(world: &mut World, field: Entity) {
    if let Some(input) = world.get::<SearchField>(field).map(|f| f.input) {
        world
            .resource_mut::<InputFocus>()
            .set(input, FocusCause::Navigated);
    }
}

/// A press on the box (not on the input, which handles its own) focuses the input.
pub(super) fn on_press(
    mut ev: On<PointerPress>,
    fields: Query<&SearchField>,
    clears: Query<(), With<SearchClear>>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary || clears.contains(ev.original_event_target()) {
        return;
    }
    let Ok(f) = fields.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let input = f.input;
    commands.queue(move |w: &mut World| {
        w.resource_mut::<InputFocus>()
            .set(input, FocusCause::Navigated);
    });
}

pub(super) fn on_clear_click(
    mut ev: On<PointerClick>,
    clears: Query<&SearchClear>,
    mut commands: Commands,
) {
    let Ok(c) = clears.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let field = c.field;
    commands.queue(move |w: &mut World| {
        set_text(w, field, "");
        focus(w, field);
    });
}

/// `Esc` in the input: with text, it clears it and keeps the focus; without, the text input has
/// already blurred (one level out).
pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    fields: Query<&SearchField>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(f) = fields.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed
        || ev.input.logical_key != Key::Escape
        || ev.original_event_target() != f.input
    {
        return;
    }
    if !f.last.is_empty() {
        ev.propagate(false);
        commands.queue(move |w: &mut World| {
            set_text(w, hop, "");
            focus(w, hop);
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn style(
    theme: Res<PrismTheme>,
    focus: Res<InputFocus>,
    mut fields: Query<(
        Entity,
        &mut SearchField,
        &mut BackgroundColor,
        &mut BorderColor,
        &mut BoxShadow,
        Option<&Look>,
    )>,
    texts: Query<&EditableText>,
    mut nodes: Query<&mut Node>,
    mut kbd_texts: Query<&mut Text>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    for (root, mut f, mut bg, mut border, mut shadow, look) in &mut fields {
        let Ok(t) = texts.get(f.input) else {
            continue;
        };
        let current = t.value().to_string();
        if current != f.last {
            f.last.clone_from(&current);
            commands.trigger(SearchChanged {
                entity: root,
                text: current,
            });
        }
        let within = look == Some(&Look::Focus)
            || focus
                .get()
                .is_some_and(|fe| fe == f.input || parents.iter_ancestors(fe).any(|a| a == root));
        let empty = f.last.is_empty();
        set(
            &mut bg.0,
            theme.color(if within {
                token::FIELD_BG_EDIT
            } else {
                token::FIELD_BG
            }),
        );
        set(
            &mut *border,
            BorderColor::all(if within {
                theme.color(token::ACCENT_GRAPH)
            } else {
                Color::NONE
            }),
        );
        let want = if within {
            BoxShadow::new(
                theme.color_a(token::ACCENT_GRAPH, 0.22),
                Val::Px(0.0),
                Val::Px(0.0),
                Val::Px(2.0),
                Val::Px(0.0),
            )
        } else {
            BoxShadow::default()
        };
        if shadow.0 != want.0 {
            *shadow = want;
        }
        let show = |on: bool| if on { Display::Flex } else { Display::None };
        let idle_hint = f.slash && empty && !within;
        if let Ok(mut t) = kbd_texts.get_mut(f.kbd) {
            let want = if within { "esc" } else { "/" };
            if t.0 != want {
                t.0 = want.to_string();
            }
        }
        for (e, d) in [
            (f.placeholder, show(empty)),
            (f.kbd, show(within || idle_hint)),
            (f.clear, show(!empty && !within)),
        ] {
            if let Ok(mut n) = nodes.get_mut(e) {
                set(&mut n.display, d);
            }
        }
    }
}
