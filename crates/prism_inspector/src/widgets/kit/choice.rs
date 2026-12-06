//! `EnumField`: a **segmented control** when there are four options or fewer (`Back | Front | None`)
//! and a **dropdown** otherwise (§5.1), the list being the [`menu`](super::menu) machinery (with a
//! search field above it from nine options).
//!
//! | Gesture | Pointer | Keyboard |
//! |---|---|---|
//! | Choose | click a segment, or the dropdown and then an entry | segmented: `Left`/`Right` (or `Up`/`Down`), `Home`, `End`; dropdown: `Enter`, `Space` or `Down` opens it, then the menu's keys |
//! | Reset | `Backspace` over it, the reset arrow | `Backspace` or `Delete` |
//! | Copy, paste | `Cmd+C`, `Cmd+V` over it (the option's text) | the same |
//!
//! The change is a [`ValueChange<usize>`] on the field (the option index).

use std::borrow::Cow;
use std::sync::Arc;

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

use super::common::{FIELD_RADIUS, KitClipboard, Modified, ResetValue, focusable, inert, set, tid};
use super::keys::{CopyValue, KitField, PasteValue};
use super::menu::{MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec, open_menu};
use super::tooltip::screen_rect;
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};

/// Up to this many options a field is segmented.
pub const MAX_SEGMENTS: usize = 4;
/// From this many options the dropdown has a search field.
pub const SEARCH_FROM: usize = 9;

/// What an enum field offers.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumSpec {
    /// The options, in order.
    pub options: Vec<Cow<'static, str>>,
    /// What reset restores.
    pub default: Option<usize>,
    /// The pillar whose accent the focus and the open state take.
    pub pillar: Pillar,
}

impl EnumSpec {
    /// A spec of options.
    pub fn new<S: Into<Cow<'static, str>>>(options: impl IntoIterator<Item = S>) -> Self {
        Self {
            options: options.into_iter().map(Into::into).collect(),
            default: None,
            pillar: Pillar::Graph,
        }
    }

    /// With a default.
    pub fn default_index(mut self, i: usize) -> Self {
        self.default = Some(i);
        self
    }
}

/// An enum field.
#[derive(Component, Clone, Debug)]
pub struct EnumField {
    /// The selected option.
    pub selected: usize,
    /// The options.
    pub spec: EnumSpec,
    segments: Vec<Entity>,
    label: Option<Entity>,
}

impl EnumField {
    /// Whether the field is a segmented control (else a dropdown).
    pub fn is_segmented(&self) -> bool {
        self.label.is_none()
    }

    /// Shows `selected` (what the model holds). Returns whether it changed.
    pub fn sync(&mut self, selected: usize) -> bool {
        let selected = selected.min(self.spec.options.len().saturating_sub(1));
        if self.selected == selected {
            return false;
        }
        self.selected = selected;
        true
    }

    /// Whether the value differs from its default.
    pub fn is_modified(&self) -> bool {
        self.spec.default.is_some_and(|d| d != self.selected)
    }
}

/// A segment of a segmented field.
#[derive(Component, Clone, Copy, Debug)]
pub struct EnumSegment {
    field: Entity,
    index: usize,
}

/// Spawns an enum field under `parent`.
pub fn spawn_enum_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    spec: EnumSpec,
    selected: usize,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let m = theme.metrics();
    let selected = selected.min(spec.options.len().saturating_sub(1));
    let segmented = spec.options.len() <= MAX_SEGMENTS;
    let root = commands
        .spawn((
            Node {
                height: Val::Px(m.field),
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(if segmented {
                    5.0
                } else {
                    FIELD_RADIUS
                })),
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            focusable(),
            tid(id.clone()),
            ChildOf(parent),
            Name::new("enum field"),
        ))
        .id();
    let mut segments = Vec::new();
    let mut label = None;
    if segmented {
        for (i, opt) in spec.options.iter().enumerate() {
            let seg = commands
                .spawn((
                    Node {
                        height: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                        border: UiRect::all(Val::Px(2.0)),
                        border_radius: BorderRadius::all(Val::Px(5.0)),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    BorderColor::all(theme.color(token::FIELD_BG)),
                    EntityCursor::System(SystemCursorIcon::Pointer),
                    Hovered::default(),
                    EnumSegment {
                        field: root,
                        index: i,
                    },
                    tid(format!("{id}.{i}")),
                    ChildOf(root),
                ))
                .id();
            commands.spawn((
                Text::new(opt.to_string()),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                inert(),
                ChildOf(seg),
            ));
            segments.push(seg);
        }
        commands.entity(root).try_insert(Node {
            height: Val::Px(m.field),
            align_items: AlignItems::Stretch,
            border_radius: BorderRadius::all(Val::Px(5.0)),
            flex_shrink: 0.0,
            ..default()
        });
    } else {
        commands.entity(root).try_insert((
            Node {
                height: Val::Px(m.field),
                min_width: Val::Px(96.0),
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS)),
                ..default()
            },
            BorderColor::all(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
        ));
        label = Some(
            commands
                .spawn((
                    Text::new(
                        spec.options
                            .get(selected)
                            .map(|s| s.to_string())
                            .unwrap_or_default(),
                    ),
                    theme.text(TextRole::Small),
                    TextColor(theme.color(token::TEXT_PRIMARY)),
                    TextLayout {
                        linebreak: LineBreak::NoWrap,
                        ..default()
                    },
                    inert(),
                    ChildOf(root),
                ))
                .id(),
        );
        commands.spawn((
            Text::new(Icon::ChevronDown.glyph().to_string()),
            theme.icon(12.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_SECONDARY)),
            inert(),
            ChildOf(root),
        ));
    }
    commands.entity(root).try_insert((
        EnumField {
            selected,
            spec,
            segments,
            label,
        },
        KitField,
    ));
    root
}

fn emit(commands: &mut Commands, source: Entity, value: usize) {
    commands.trigger(ValueChange {
        source,
        value,
        is_final: true,
    });
}

fn choose(commands: &mut Commands, root: Entity, f: &mut EnumField, i: usize) {
    if i < f.spec.options.len() && i != f.selected {
        f.selected = i;
        emit(commands, root, i);
    }
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    segments: Query<&EnumSegment>,
    mut fields: Query<(&mut EnumField, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    if let Ok(seg) = segments.get(ev.entity) {
        ev.propagate(false);
        if let Ok((mut f, disabled)) = fields.get_mut(seg.field)
            && !disabled
        {
            choose(&mut commands, seg.field, &mut f, seg.index);
        }
        return;
    }
    if let Ok((f, disabled)) = fields.get(ev.entity)
        && !f.is_segmented()
    {
        ev.propagate(false);
        if !disabled {
            let root = ev.entity;
            commands.queue(move |w: &mut World| open_dropdown(w, root));
        }
    }
}

/// Opens the dropdown menu of the enum field `root`, as a click on it does (for a script that
/// wants the menu open in a picture).
pub fn open_dropdown(world: &mut World, root: Entity) {
    let Some(f) = world.get::<EnumField>(root).cloned() else {
        return;
    };
    let rect = {
        let (Some(c), Some(t)) = (
            world.get::<ComputedNode>(root),
            world.get::<UiGlobalTransform>(root),
        ) else {
            return;
        };
        screen_rect(c, t)
    };
    let items: Vec<MenuItem> = f
        .spec
        .options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            MenuEntry::new(format!("opt.{i}"), o.to_string())
                .checked(i == f.selected)
                .into()
        })
        .collect();
    open_menu(
        world,
        root,
        MenuSpec {
            items: Arc::new(items),
            search: f.spec.options.len() >= SEARCH_FROM,
        },
        MenuOrigin::Below(rect),
        None,
    );
}

pub(super) fn on_menu_chosen(
    ev: On<MenuChosen>,
    mut fields: Query<&mut EnumField>,
    mut commands: Commands,
) {
    let Ok(mut f) = fields.get_mut(ev.entity) else {
        return;
    };
    if let Some(i) = ev
        .id
        .strip_prefix("opt.")
        .and_then(|s| s.parse::<usize>().ok())
    {
        choose(&mut commands, ev.entity, &mut f, i);
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    mut fields: Query<(&mut EnumField, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok((mut f, disabled)) = fields.get_mut(hop) else {
        return;
    };
    if disabled || ev.original_event_target() != hop || ev.input.state != ButtonState::Pressed {
        return;
    }
    let n = f.spec.options.len();
    if n == 0 {
        return;
    }
    let key = ev.input.logical_key.clone();
    if f.is_segmented() {
        let target = match key {
            Key::ArrowLeft | Key::ArrowUp => Some(f.selected.saturating_sub(1)),
            Key::ArrowRight | Key::ArrowDown => Some((f.selected + 1).min(n - 1)),
            Key::Home => Some(0),
            Key::End => Some(n - 1),
            _ => None,
        };
        if let Some(i) = target {
            ev.propagate(false);
            choose(&mut commands, hop, &mut f, i);
        }
    } else if matches!(key, Key::Enter | Key::Space | Key::ArrowDown) {
        ev.propagate(false);
        commands.queue(move |w: &mut World| open_dropdown(w, hop));
    }
}

pub(super) fn on_reset(
    ev: On<ResetValue>,
    mut fields: Query<&mut EnumField>,
    mut commands: Commands,
) {
    if let Ok(mut f) = fields.get_mut(ev.entity)
        && let Some(d) = f.spec.default
    {
        choose(&mut commands, ev.entity, &mut f, d);
    }
}

pub(super) fn on_copy(
    ev: On<CopyValue>,
    fields: Query<&EnumField>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    if let Ok(f) = fields.get(ev.entity)
        && let Some(o) = f.spec.options.get(f.selected)
    {
        clip.copy(o, system.as_deref_mut());
    }
}

pub(super) fn on_paste(
    ev: On<PasteValue>,
    mut fields: Query<&mut EnumField>,
    clip: Res<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok(mut f) = fields.get_mut(ev.entity) else {
        return;
    };
    let Some(text) = clip.paste(system.as_deref_mut()) else {
        return;
    };
    let text = text.trim().to_lowercase();
    if let Some(i) = f.spec.options.iter().position(|o| o.to_lowercase() == text) {
        choose(&mut commands, ev.entity, &mut f, i);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn style(
    theme: Res<PrismTheme>,
    fields: Query<(
        Entity,
        &EnumField,
        &Hovered,
        Has<InteractionDisabled>,
        Has<Modified>,
    )>,
    mut segments: Query<
        (&Hovered, &mut BackgroundColor, &Children),
        (With<EnumSegment>, Without<EnumField>),
    >,
    mut roots: Query<(&mut BackgroundColor, &mut BorderColor), With<EnumField>>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut commands: Commands,
) {
    for (root, f, hovered, disabled, modified) in &fields {
        if f.is_segmented() {
            for (i, seg) in f.segments.iter().enumerate() {
                let Ok((h, mut bg, kids)) = segments.get_mut(*seg) else {
                    continue;
                };
                let on = i == f.selected;
                set(
                    &mut bg.0,
                    if on {
                        theme.color(token::SURFACE_FLOAT)
                    } else if h.get() && !disabled {
                        theme.color(token::SURFACE_HIGH)
                    } else {
                        Color::NONE
                    },
                );
                let ink = if disabled {
                    token::TEXT_DISABLED
                } else if on || h.get() {
                    token::TEXT_PRIMARY
                } else {
                    token::TEXT_SECONDARY
                };
                for k in kids.iter() {
                    if let Ok((_, mut c)) = texts.get_mut(k) {
                        set(&mut c.0, theme.color(&ink));
                    }
                }
            }
        } else {
            if let Ok((mut bg, mut border)) = roots.get_mut(root) {
                set(&mut bg.0, theme.color(token::FIELD_BG));
                set(
                    &mut *border,
                    BorderColor::all(if hovered.get() && !disabled {
                        theme.color(token::BORDER_STRONG)
                    } else {
                        Color::NONE
                    }),
                );
            }
            if let Some(l) = f.label
                && let Ok((mut t, mut c)) = texts.get_mut(l)
            {
                let shown = f
                    .spec
                    .options
                    .get(f.selected)
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if t.0 != shown {
                    t.0 = shown;
                }
                set(
                    &mut c.0,
                    theme.color(if disabled {
                        token::TEXT_DISABLED
                    } else {
                        token::TEXT_PRIMARY
                    }),
                );
            }
        }
        match (f.is_modified(), modified) {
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
