//! `KitButton`: the buttons of a panel header (§3.8.2, prism-az1.29). The **one primary button**
//! of a panel takes the accent of the panel's pillar (Save is amber in Materials, pink in VFX,
//! violet in the graph workspace): Feathers' primary button reads one token for every panel
//! (`FILL_ACCENT`, the graph's violet), so the panels that moved to the Details control set draw
//! their own, from [`Pillar::accent`], `strong` and `dim`.
//!
//! A button sends `bevy_ui_widgets::Activate` (the same event a Feathers button sends) on a
//! click and on `Enter` or `Space`, so a script that triggers `Activate` on it works as before. A
//! disabled button (`InteractionDisabled`) is gray and answers nothing.

use std::borrow::Cow;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use bevy::window::SystemCursorIcon;

use super::common::{FIELD_RADIUS, focusable, inert, set, tid};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};

/// The look of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// The panel's one primary action: the pillar's accent with a dark label.
    Primary,
    /// A raised surface with a border (`Save as…`).
    Secondary,
    /// No fill until hovered (an icon button).
    Ghost,
}

/// A button. `label` and `icon` are the parts the host may change (the label of a button that
/// turns from *Save* to *Save as…*).
#[derive(Component, Clone, Copy, Debug)]
pub struct KitButton {
    /// The look.
    pub kind: ButtonKind,
    /// The pillar whose accent a primary button wears.
    pub pillar: Pillar,
    /// The label's `Text` (none on an icon button).
    pub label: Option<Entity>,
    /// The icon's `Text`.
    pub icon: Option<Entity>,
    /// The shortcut hint's tag (its child is the `Text`).
    pub kbd: Option<Entity>,
    kbd_text: Option<Entity>,
}

/// Spawns a button under `parent`. `label` may be empty (an icon button, which then has the
/// density's hit target for a width), `kbd` is a shortcut hint drawn in a small tag (`⌘S`).
#[allow(clippy::too_many_arguments)]
pub fn spawn_button(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    label: &str,
    icon: Option<Icon>,
    kbd: Option<&str>,
    kind: ButtonKind,
    pillar: Pillar,
) -> Entity {
    let m = theme.metrics();
    let height = m.field.max(m.hit);
    let icon_only = label.is_empty();
    let root = commands
        .spawn((
            Node {
                height: Val::Px(height),
                min_width: if icon_only {
                    Val::Px(height)
                } else {
                    Val::Px(0.0)
                },
                padding: UiRect::axes(Val::Px(if icon_only { 0.0 } else { 10.0 }), Val::Px(0.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                column_gap: Val::Px(6.0),
                flex_shrink: 0.0,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS + 1.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            tid(id.into()),
            ChildOf(parent),
            Name::new("button"),
        ))
        .id();
    let icon_e = icon.map(|i| {
        commands
            .spawn((
                Text::new(i.glyph().to_string()),
                theme.icon(14.0),
                ICON_LINE_HEIGHT,
                TextColor(theme.color(token::TEXT_PRIMARY)),
                inert(),
                ChildOf(root),
            ))
            .id()
    });
    let label_e = (!icon_only).then(|| {
        commands
            .spawn((
                Text::new(label),
                theme.text(TextRole::SmallStrong),
                TextColor(theme.color(token::TEXT_PRIMARY)),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                inert(),
                ChildOf(root),
            ))
            .id()
    });
    let kbd_e = kbd.map(|k| {
        let tag = commands
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(5.0), Val::Px(0.0)),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                inert(),
                ChildOf(root),
            ))
            .id();
        let text = commands
            .spawn((
                Text::new(k),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_PRIMARY)),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                inert(),
                ChildOf(tag),
            ))
            .id();
        (tag, text)
    });
    commands.entity(root).try_insert(KitButton {
        kind,
        pillar,
        label: label_e,
        icon: icon_e,
        kbd: kbd_e.map(|k| k.0),
        kbd_text: kbd_e.map(|k| k.1),
    });
    root
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    buttons: Query<Has<InteractionDisabled>, With<KitButton>>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(disabled) = buttons.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    if !disabled {
        commands.trigger(Activate { entity: ev.entity });
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    buttons: Query<Has<InteractionDisabled>, With<KitButton>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(disabled) = buttons.get(hop) else {
        return;
    };
    if ev.original_event_target() != hop || ev.input.state != ButtonState::Pressed {
        return;
    }
    if matches!(ev.input.logical_key, Key::Enter | Key::Space) {
        ev.propagate(false);
        if !disabled {
            commands.trigger(Activate { entity: hop });
        }
    }
}

type ButtonQuery<'a> = (
    &'a KitButton,
    &'a Hovered,
    Has<InteractionDisabled>,
    &'a mut BackgroundColor,
    &'a mut BorderColor,
);

pub(super) fn style(
    theme: Res<PrismTheme>,
    mut buttons: Query<ButtonQuery>,
    mut texts: Query<&mut TextColor>,
    mut nodes: Query<&mut BackgroundColor, Without<KitButton>>,
) {
    for (b, hovered, disabled, mut bg, mut border) in &mut buttons {
        let hot = hovered.get() && !disabled;
        let (fill, line, ink) = match (b.kind, disabled) {
            (ButtonKind::Primary, false) => (
                theme.color(if hot {
                    b.pillar.strong()
                } else {
                    b.pillar.accent()
                }),
                theme.color(b.pillar.accent()),
                theme.color(token::TEXT_ON_ACCENT),
            ),
            (ButtonKind::Primary, true) | (ButtonKind::Secondary, true) => (
                theme.color(token::SURFACE_HIGH),
                theme.color(token::BORDER_SUBTLE),
                theme.color(token::TEXT_DISABLED),
            ),
            (ButtonKind::Secondary, false) => (
                theme.color(if hot {
                    token::SURFACE_FLOAT
                } else {
                    token::SURFACE_HIGH
                }),
                theme.color(if hot {
                    token::BORDER_STRONG
                } else {
                    token::BORDER_DEFAULT
                }),
                theme.color(token::TEXT_PRIMARY),
            ),
            (ButtonKind::Ghost, true) => {
                (Color::NONE, Color::NONE, theme.color(token::TEXT_DISABLED))
            }
            (ButtonKind::Ghost, false) => (
                if hot {
                    theme.color(token::SURFACE_HIGH)
                } else {
                    Color::NONE
                },
                Color::NONE,
                theme.color(if hot {
                    token::TEXT_PRIMARY
                } else {
                    token::TEXT_SECONDARY
                }),
            ),
        };
        set(&mut bg.0, fill);
        set(&mut *border, BorderColor::all(line));
        for e in [b.label, b.icon, b.kbd_text].into_iter().flatten() {
            if let Ok(mut c) = texts.get_mut(e) {
                set(&mut c.0, ink);
            }
        }
        // The shortcut tag: a tinted pill on a primary button, the dim ink elsewhere.
        if let Some(tag) = b.kbd {
            if let Ok(mut c) = nodes.get_mut(tag) {
                let tint = if b.kind == ButtonKind::Primary && !disabled {
                    theme.color_a(token::TEXT_ON_ACCENT, 0.14)
                } else {
                    Color::NONE
                };
                set(&mut c.0, tint);
            }
        }
    }
}
