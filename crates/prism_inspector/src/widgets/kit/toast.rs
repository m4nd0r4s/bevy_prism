//! `Toast` (`docs/ux-overhaul-proposal.md` §3.6): a notification at the bottom right, above the
//! status bar, **at most three visible**, each with a severity icon, a title, one detail line and
//! an **action** (`Open`, `Undo`, `Copy`, `Fix`).
//!
//! Severity decides the lifetime: info and success go in 4 s, warnings in 8 s, **errors stay until
//! dismissed** with a count when the same one repeats (`×3`: a toast with the same key, or the same
//! title and detail, is counted, not stacked). The rest wait in a queue for a free slot.
//!
//! Trigger [`ShowToast`] from anywhere (`commands.trigger(ShowToast::error(..))`); the action
//! button triggers [`ToastAction`]. A toast is **9 entities** (the card, the icon, the text column,
//! the title, the count, the detail, the action and its label, the close button); the host is one
//! more, spawned with the first toast.

use std::time::Duration;

use bevy::feathers::theme::ThemeToken;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::window::SystemCursorIcon;

use super::common::{focusable, inert, tid};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Elevation, PrismTheme, TextRole, box_shadow, token};

/// How many toasts show at once.
pub const MAX_VISIBLE: usize = 3;

/// How serious a toast is: its icon, its color and how long it stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Information: 4 s.
    Info,
    /// Done: 4 s.
    Success,
    /// A warning: 8 s.
    Warning,
    /// An error: until dismissed.
    Error,
}

impl Severity {
    /// How long the toast stays; `None` is until dismissed.
    pub fn lifetime(self) -> Option<Duration> {
        match self {
            Severity::Info | Severity::Success => Some(Duration::from_secs(4)),
            Severity::Warning => Some(Duration::from_secs(8)),
            Severity::Error => None,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Severity::Info => Icon::Info,
            Severity::Success => Icon::Check,
            Severity::Warning | Severity::Error => Icon::Warning,
        }
    }

    fn ink(self) -> ThemeToken {
        match self {
            Severity::Info => token::STATUS_INFO,
            Severity::Success => token::STATUS_SUCCESS,
            Severity::Warning => token::STATUS_WARNING,
            Severity::Error => token::STATUS_ERROR,
        }
    }
}

/// An action button on a toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastActionSpec {
    /// What [`ToastAction`] reports.
    pub id: String,
    /// The button's text: a verb.
    pub label: String,
}

/// Asks for a toast.
#[derive(Event, Clone, Debug)]
pub struct ShowToast {
    /// The severity.
    pub severity: Severity,
    /// The title: what happened.
    pub title: String,
    /// One line: why, or what changed.
    pub detail: String,
    /// The action button.
    pub action: Option<ToastActionSpec>,
    /// A toast with the same key counts up instead of stacking.
    pub key: Option<String>,
}

impl ShowToast {
    fn new(severity: Severity, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            severity,
            title: title.into(),
            detail: detail.into(),
            action: None,
            key: None,
        }
    }

    /// An information toast.
    pub fn info(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(Severity::Info, title, detail)
    }

    /// A success toast.
    pub fn success(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(Severity::Success, title, detail)
    }

    /// A warning toast.
    pub fn warning(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(Severity::Warning, title, detail)
    }

    /// An error toast (stays until dismissed).
    pub fn error(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(Severity::Error, title, detail)
    }

    /// With an action button.
    pub fn action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.action = Some(ToastActionSpec {
            id: id.into(),
            label: label.into(),
        });
        self
    }

    /// With a key for counting repeats.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// The action button of a toast was pressed.
#[derive(Event, Clone, Debug)]
pub struct ToastAction {
    /// The action's id.
    pub id: String,
    /// The toast's number (the `n` of its `TestId`s `toast.n`).
    pub toast: u32,
}

/// A toast that shows.
#[derive(Clone, Debug)]
struct Shown {
    n: u32,
    card: Entity,
    title: Entity,
    count_text: Entity,
    count: u32,
    severity: Severity,
    key: String,
    born: Duration,
}

/// Where the toast host sits: its distance from the window's right and bottom edges, logical px.
/// The shell sets it (the zone's width and the status bar's height, prism-az1.37); the defaults
/// are for a window without a shell.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ToastAnchor {
    /// Distance from the right edge.
    pub right: f32,
    /// Distance from the bottom edge.
    pub bottom: f32,
}

impl Default for ToastAnchor {
    fn default() -> Self {
        Self {
            right: 12.0,
            bottom: 36.0,
        }
    }
}

/// Moves the host when the anchor changes (the zone was resized, the status bar appeared).
pub(super) fn place_host(
    anchor: Res<ToastAnchor>,
    toasts: Res<Toasts>,
    mut nodes: Query<&mut Node>,
) {
    if let Some(h) = toasts.host
        && let Ok(mut n) = nodes.get_mut(h)
    {
        super::common::set(&mut n.right, Val::Px(anchor.right));
        super::common::set(&mut n.bottom, Val::Px(anchor.bottom));
    }
}

/// The toasts: the ones that show and the ones that wait.
#[derive(Resource, Default)]
pub struct Toasts {
    host: Option<Entity>,
    queue: Vec<(ShowToast, u32)>,
    shown: Vec<Shown>,
    next: u32,
}

impl Toasts {
    /// The numbers of the toasts that show, oldest first.
    pub fn visible(&self) -> Vec<u32> {
        self.shown.iter().map(|s| s.n).collect()
    }

    /// How many wait for a slot.
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// The count (`×n`) of a shown toast.
    pub fn count_of(&self, n: u32) -> Option<u32> {
        self.shown.iter().find(|s| s.n == n).map(|s| s.count)
    }

    /// Nothing shows and nothing waits (the kit's toast system has nothing to do).
    pub fn is_idle(&self) -> bool {
        self.queue.is_empty() && self.shown.is_empty()
    }

    /// Drops every toast, shown or waiting.
    pub fn clear(&mut self, commands: &mut Commands) {
        self.queue.clear();
        for s in self.shown.drain(..) {
            commands.entity(s.card).try_despawn();
        }
    }
}

/// A button of a toast: the action or the close button.
#[derive(Component, Clone, Debug)]
pub struct ToastButton {
    n: u32,
    action: Option<String>,
}

/// "Do not disturb" (§3.6): info and success toasts do not show; warnings and errors still do.
/// The notification center records them all.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToastPolicy {
    /// Silence info and success.
    pub do_not_disturb: bool,
}

pub(super) fn on_show(ev: On<ShowToast>, policy: Res<ToastPolicy>, mut toasts: ResMut<Toasts>) {
    if policy.do_not_disturb && matches!(ev.severity, Severity::Info | Severity::Success) {
        return;
    }
    let key = ev
        .key
        .clone()
        .unwrap_or_else(|| format!("{}\n{}", ev.title, ev.detail));
    // The same toast again: counted (a waiting one too).
    if let Some(s) = toasts.shown.iter_mut().find(|s| s.key == key) {
        s.count += 1;
        s.born = Duration::MAX;
        return;
    }
    if let Some((_, n)) = toasts.queue.iter_mut().find(|(q, _)| {
        q.key
            .clone()
            .unwrap_or_else(|| format!("{}\n{}", q.title, q.detail))
            == key
    }) {
        *n += 1;
        return;
    }
    toasts.queue.push((ev.clone(), 1));
}

/// Moves waiting toasts into free slots, retires the ones whose time is up, updates the counts.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    anchor: Res<ToastAnchor>,
    mut toasts: ResMut<Toasts>,
    theme: Res<PrismTheme>,
    time: Res<Time<Real>>,
    mut texts: Query<&mut Text>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    if toasts.queue.is_empty() && toasts.shown.is_empty() {
        return;
    }
    let now = time.elapsed();
    // Counts (a repeat resets the clock: `born` was set to MAX).
    for s in &mut toasts.shown {
        if s.born == Duration::MAX {
            s.born = now;
        }
        if let Ok(mut t) = texts.get_mut(s.count_text) {
            let want = if s.count > 1 {
                format!("×{}", s.count)
            } else {
                String::new()
            };
            if t.0 != want {
                t.0 = want;
            }
        }
        if let Ok(mut n) = nodes.get_mut(s.count_text) {
            let d = if s.count > 1 {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != d {
                n.display = d;
            }
        }
        let _ = s.title;
    }
    // Retire.
    let expired: Vec<usize> = toasts
        .shown
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.severity
                .lifetime()
                .is_some_and(|life| now.saturating_sub(s.born) >= life)
        })
        .map(|(i, _)| i)
        .collect();
    for i in expired.into_iter().rev() {
        let s = toasts.shown.remove(i);
        commands.entity(s.card).try_despawn();
    }
    // Fill the free slots.
    while toasts.shown.len() < MAX_VISIBLE && !toasts.queue.is_empty() {
        let (req, repeats) = toasts.queue.remove(0);
        let host = match toasts.host {
            Some(h) => h,
            None => {
                let h = commands
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            right: Val::Px(anchor.right),
                            bottom: Val::Px(anchor.bottom),
                            width: Val::Px(360.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(8.0),
                            ..default()
                        },
                        GlobalZIndex(crate::theme::layer::TOASTS),
                        inert(),
                        tid("toast.host"),
                        Name::new("toast host"),
                    ))
                    .id();
                toasts.host = Some(h);
                h
            }
        };
        toasts.next += 1;
        let n = toasts.next;
        let key = req
            .key
            .clone()
            .unwrap_or_else(|| format!("{}\n{}", req.title, req.detail));
        let card = spawn_toast(&mut commands, &theme, host, n, &req);
        toasts.shown.push(Shown {
            n,
            card: card.0,
            title: card.1,
            count_text: card.2,
            count: repeats,
            severity: req.severity,
            key,
            born: now,
        });
    }
}

/// A toast drawn in place (the gallery and the docs show one without waiting for a trigger).
/// `n` numbers its `TestId`s; use one that no real toast has (1000 and up).
pub fn spawn_toast_preview(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    n: u32,
    req: &ShowToast,
) -> Entity {
    let (card, _, count) = spawn_toast(commands, theme, parent, n, req);
    if let Some(key) = &req.key
        && let Some(times) = key
            .strip_prefix("repeat:")
            .and_then(|s| s.parse::<u32>().ok())
    {
        commands.queue(move |w: &mut World| {
            if let Some(mut t) = w.get_mut::<Text>(count) {
                t.0 = format!("×{times}");
            }
            if let Some(mut node) = w.get_mut::<Node>(count) {
                node.display = Display::Flex;
            }
        });
    }
    card
}

fn spawn_toast(
    commands: &mut Commands,
    theme: &PrismTheme,
    host: Entity,
    n: u32,
    req: &ShowToast,
) -> (Entity, Entity, Entity) {
    let hit = theme.metrics().hit;
    let ink = req.severity.ink();
    let mut card = commands.spawn((
        Node {
            align_items: AlignItems::FlexStart,
            column_gap: Val::Px(10.0),
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(10.0)),
            ..default()
        },
        BackgroundColor(theme.color(token::SURFACE_FLOAT)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        tid(format!("toast.{n}")),
        ChildOf(host),
        Name::new("toast"),
    ));
    if let Some(shadow) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        card.insert(shadow);
    }
    let card = card.id();
    commands.spawn((
        Text::new(req.severity.icon().glyph().to_string()),
        theme.icon(16.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(ink)),
        Node {
            margin: UiRect::top(Val::Px(1.0)),
            ..default()
        },
        inert(),
        ChildOf(card),
    ));
    let col = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            inert(),
            ChildOf(card),
        ))
        .id();
    // Title, and the count as a chip on the same line.
    let title_row = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                ..default()
            },
            inert(),
            ChildOf(col),
        ))
        .id();
    let title = commands
        .spawn((
            Text::new(req.title.clone()),
            theme.text(TextRole::BodyStrong),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            inert(),
            tid(format!("toast.{n}.title")),
            ChildOf(title_row),
        ))
        .id();
    let count = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::CaptionStrong),
            TextColor(theme.color(token::STATUS_ERROR)),
            Node {
                display: Display::None,
                padding: UiRect::axes(Val::Px(6.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(9.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::STATUS_ERROR_DIM)),
            BorderColor::all(theme.color_a(token::STATUS_ERROR, 0.3)),
            inert(),
            tid(format!("toast.{n}.count")),
            ChildOf(title_row),
        ))
        .id();
    commands.spawn((
        Text::new(req.detail.clone()),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(col),
    ));
    if let Some(a) = &req.action {
        let btn = commands
            .spawn((
                Node {
                    height: Val::Px(hit.max(22.0)),
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(0.0)),
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(theme.color(token::SURFACE_HIGH)),
                BorderColor::all(theme.color(token::BORDER_DEFAULT)),
                EntityCursor::System(SystemCursorIcon::Pointer),
                focusable(),
                ToastButton {
                    n,
                    action: Some(a.id.clone()),
                },
                tid(format!("toast.{n}.action")),
                ChildOf(card),
            ))
            .id();
        commands.spawn((
            Text::new(a.label.clone()),
            theme.text(TextRole::SmallStrong),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            inert(),
            ChildOf(btn),
        ));
    }
    commands.spawn((
        Text::new(Icon::Close.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_TERTIARY)),
        Node {
            width: Val::Px(hit),
            height: Val::Px(hit),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            flex_shrink: 0.0,
            margin: UiRect::new(Val::Px(-4.0), Val::Px(-6.0), Val::Px(-5.0), Val::Px(0.0)),
            ..default()
        },
        BackgroundColor(Color::NONE),
        EntityCursor::System(SystemCursorIcon::Pointer),
        focusable(),
        ToastButton { n, action: None },
        tid(format!("toast.{n}.close")),
        ChildOf(card),
    ));
    (card, title, count)
}

fn press(commands: &mut Commands, button: &ToastButton) {
    if let Some(id) = &button.action {
        commands.trigger(ToastAction {
            id: id.clone(),
            toast: button.n,
        });
    }
    let n = button.n;
    commands.queue(move |w: &mut World| dismiss(w, n));
}

/// Dismisses toast `n`.
pub fn dismiss(world: &mut World, n: u32) {
    let Some(mut toasts) = world.remove_resource::<Toasts>() else {
        return;
    };
    if let Some(i) = toasts.shown.iter().position(|s| s.n == n) {
        let s = toasts.shown.remove(i);
        if let Ok(e) = world.get_entity_mut(s.card) {
            e.despawn();
        }
    }
    world.insert_resource(toasts);
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    buttons: Query<&ToastButton>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(b) = buttons.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    press(&mut commands, b);
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    buttons: Query<&ToastButton>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(b) = buttons.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed || ev.original_event_target() != hop {
        return;
    }
    if matches!(ev.input.logical_key, Key::Enter | Key::Space) {
        ev.propagate(false);
        press(&mut commands, b);
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    buttons: Query<(&Hovered, &ToastButton, &mut BackgroundColor)>,
) {
    for (hovered, b, mut bg) in buttons {
        let want = if b.action.is_some() {
            theme.color(if hovered.get() {
                token::SURFACE_FLOAT
            } else {
                token::SURFACE_HIGH
            })
        } else if hovered.get() {
            theme.color(token::SURFACE_HIGH)
        } else {
            Color::NONE
        };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}
