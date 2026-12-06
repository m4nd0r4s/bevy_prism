//! `Chip`: a small pill with a label and an optional icon (§3.8): a status (`×3`, `>1`), a
//! filter (`All`, `Modified 2`, `Favorites`) or a toggle (`linear`). A filter chip is a
//! [`ChipButton`]: its pill is 20 px, its hit area is at least the density's minimum.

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
use bevy::ui_widgets::ValueChange;
use bevy::window::SystemCursorIcon;

use super::common::{focusable, inert, set, tid};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};

/// The look of a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipTone {
    /// Gray: a plain label.
    Neutral,
    /// Green: healthy.
    Ok,
    /// Red: an error or a count of them.
    Err,
    /// Orange: a warning (`>1` on an HDR color).
    Warn,
    /// Blue: information.
    Info,
    /// The accent: a filter that is on.
    On,
}

impl ChipTone {
    /// `(ink, fill, border)` tokens and the fill's alpha.
    fn colors(self, theme: &PrismTheme, pillar: Pillar) -> (Color, Color, Color) {
        match self {
            ChipTone::Neutral => (
                theme.color(token::TEXT_SECONDARY),
                theme.color(token::SURFACE_HIGH),
                theme.color(token::BORDER_SUBTLE),
            ),
            ChipTone::Ok => (
                theme.color(token::STATUS_SUCCESS),
                theme.color(token::STATUS_SUCCESS_DIM),
                theme.color_a(token::STATUS_SUCCESS, 0.25),
            ),
            ChipTone::Err => (
                theme.color(token::STATUS_ERROR),
                theme.color(token::STATUS_ERROR_DIM),
                theme.color_a(token::STATUS_ERROR, 0.3),
            ),
            ChipTone::Warn => (
                theme.color(token::STATUS_WARNING),
                theme.color(token::STATUS_WARNING_DIM),
                theme.color_a(token::STATUS_WARNING, 0.3),
            ),
            ChipTone::Info => (
                theme.color(token::STATUS_INFO),
                theme.color(token::STATUS_INFO_DIM),
                theme.color_a(token::STATUS_INFO, 0.3),
            ),
            ChipTone::On => (
                theme.color(pillar.accent()),
                theme.color_a(pillar.accent(), 0.16),
                theme.color_a(pillar.accent(), 0.4),
            ),
        }
    }
}

/// A chip's pill (the plain, non-interactive chip is just this).
#[derive(Component, Clone, Copy, Debug)]
pub struct Chip {
    /// The look.
    pub tone: ChipTone,
    /// The label's `Text`.
    pub label: Entity,
}

/// Spawns a plain chip: a 20 px pill with an optional icon and a label.
pub fn spawn_chip(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    label: &str,
    tone: ChipTone,
    icon: Option<Icon>,
) -> Entity {
    build_chip(commands, theme, parent, label, tone, icon).0
}

/// `(pill, label, icon)`.
fn build_chip(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    label: &str,
    tone: ChipTone,
    icon: Option<Icon>,
) -> (Entity, Entity, Option<Entity>) {
    let (ink, fill, border) = tone.colors(theme, Pillar::Graph);
    let pill = commands
        .spawn((
            Node {
                height: Val::Px(20.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(5.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(fill),
            BorderColor::all(border),
            inert(),
            ChildOf(parent),
            Name::new("chip"),
        ))
        .id();
    let icon_e = icon.map(|i| {
        commands
            .spawn((
                Text::new(i.glyph().to_string()),
                theme.icon(12.0),
                ICON_LINE_HEIGHT,
                TextColor(ink),
                inert(),
                ChildOf(pill),
            ))
            .id()
    });
    let text = commands
        .spawn((
            Text::new(label),
            theme.text(TextRole::CaptionStrong),
            TextColor(ink),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(pill),
        ))
        .id();
    commands.entity(pill).try_insert(Chip { tone, label: text });
    (pill, text, icon_e)
}

/// A filter or toggle chip.
#[derive(Component, Clone, Copy, Debug)]
pub struct ChipButton {
    /// On: the chip takes the accent.
    pub on: bool,
    /// The pillar whose accent an "on" chip wears (the graph's violet unless a panel says so).
    pub pillar: Pillar,
    /// The pill inside the hit area.
    pub pill: Entity,
    /// The label's `Text`.
    pub label: Entity,
    icon: Option<Entity>,
}

/// Spawns a chip button under `parent`; it toggles on click, `Space` and `Enter`
/// ([`ValueChange<bool>`]).
pub fn spawn_chip_button(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    label: &str,
    icon: Option<Icon>,
    on: bool,
) -> Entity {
    let hit = theme.metrics().hit.max(20.0);
    let root = commands
        .spawn((
            Node {
                height: Val::Px(hit),
                min_width: Val::Px(hit),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.0,
                ..default()
            },
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            tid(id.into()),
            ChildOf(parent),
            Name::new("chip button"),
        ))
        .id();
    let tone = if on { ChipTone::On } else { ChipTone::Neutral };
    let (pill, label_e, icon_e) = build_chip(commands, theme, root, label, tone, icon);
    commands.entity(root).try_insert(ChipButton {
        on,
        pillar: Pillar::Graph,
        pill,
        label: label_e,
        icon: icon_e,
    });
    root
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    mut chips: Query<(&mut ChipButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok((mut c, disabled)) = chips.get_mut(ev.entity) else {
        return;
    };
    ev.propagate(false);
    if !disabled {
        c.on = !c.on;
        commands.trigger(ValueChange {
            source: ev.entity,
            value: c.on,
            is_final: true,
        });
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    mut chips: Query<(&mut ChipButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok((mut c, disabled)) = chips.get_mut(hop) else {
        return;
    };
    if disabled || ev.original_event_target() != hop || ev.input.state != ButtonState::Pressed {
        return;
    }
    if matches!(ev.input.logical_key, Key::Space | Key::Enter) {
        ev.propagate(false);
        c.on = !c.on;
        commands.trigger(ValueChange {
            source: hop,
            value: c.on,
            is_final: true,
        });
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    chips: Query<(&ChipButton, &Hovered)>,
    mut pills: Query<(&mut BackgroundColor, &mut BorderColor, &mut Chip)>,
    mut texts: Query<&mut TextColor>,
) {
    for (b, hovered) in &chips {
        let tone = if b.on {
            ChipTone::On
        } else {
            ChipTone::Neutral
        };
        let Ok((mut bg, mut border, mut chip)) = pills.get_mut(b.pill) else {
            continue;
        };
        if chip.tone != tone {
            chip.tone = tone;
        }
        let (ink, mut fill, line) = tone.colors(&theme, b.pillar);
        if hovered.get() && !b.on {
            fill = theme.color(token::SURFACE_FLOAT);
        }
        set(&mut bg.0, fill);
        set(&mut *border, BorderColor::all(line));
        for e in [Some(b.label), b.icon].into_iter().flatten() {
            if let Ok(mut c) = texts.get_mut(e) {
                set(&mut c.0, ink);
            }
        }
    }
}
