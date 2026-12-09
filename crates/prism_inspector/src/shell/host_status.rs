//! Status items of a host application (session U8t, prism-az1.118): the middle of the status bar
//! belongs to the host as much as to Prism. A host adds an item, updates it and removes it at run
//! time through [`HostStatus`], the way it reports a group's badge through
//! [`PageStatus`](super::PageStatus):
//!
//! ```
//! use bevy::prelude::*;
//! use prism_inspector::fonts::Icon;
//! use prism_inspector::Panel;
//! use prism_inspector::shell::{HostStatus, StatusItem, StatusTone};
//!
//! fn build_status(mut status: ResMut<HostStatus>, errors: u32, percent: Option<u32>) {
//!     match (percent, errors) {
//!         (Some(p), _) => status.set(
//!             StatusItem::new("studio.build", format!("Building… {p}%")).tone(StatusTone::Busy),
//!         ),
//!         (None, 0) => status.remove("studio.build"),
//!         (None, n) => status.set(
//!             StatusItem::new("studio.build", format!("Build: {n} error{}", if n == 1 { "" } else { "s" }))
//!                 .icon(Icon::Error)
//!                 .tone(StatusTone::Error)
//!                 .tooltip("Build", "The last cargo build failed. Click for the log.")
//!                 .opens(Panel::new("studio.build")),
//!         ),
//!     }
//! }
//! ```
//!
//! - An item is an **id** (unique; setting the same id again replaces it), an optional **icon**, a
//!   **text**, a **tone** (neutral, ok, warning, error, busy: a busy item shows a spinning
//!   icon), an optional **tooltip** and an optional **click**: open a page, run a palette command
//!   by id, or nothing but the [`StatusItemClicked`] message every clickable item writes.
//! - Items show in the status bar's middle zone, in `order` and then in the order they were first
//!   set. The bar is not rebuilt: each item is an entity that is made once, and only the parts
//!   that differ are written. `set` of an item that did not change does nothing, and the
//!   shell's sync systems wait for [`HostStatus::generation`] to move, so calling `set` every
//!   frame is free.
//! - A busy item's spinner asks the loop for redraws (`RequestRedraw`) while it is on screen and
//!   motion is not reduced; nothing else of the shell does (the shell sleeps when nothing
//!   changes).

use std::collections::HashMap;

use bevy::picking::cursor::EntityCursor;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::{RequestRedraw, SystemCursorIcon};

use super::build::{icon_text, label};
use super::status::StatusItems;
use super::{STATUS_H, ShellAction, ShellButton};
use crate::fonts::Icon;
use crate::panels::{InspectorUi, Panel};
use crate::theme::{PrismTheme, TextRole, token};
use crate::widgets::kit::Tooltip;
use crate::widgets::kit::common::{focusable, set, tid};

/// How an item reads: the color of its icon and text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    /// Plain.
    #[default]
    Neutral,
    /// Good news (a build that passed).
    Ok,
    /// Needs a look.
    Warning,
    /// Failed.
    Error,
    /// Work in progress: the icon is a spinner when the item has none of its own.
    Busy,
}

/// What a click on an item does besides writing [`StatusItemClicked`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusClick {
    /// Opens a page.
    Page(Panel),
    /// Runs a palette command by id (`CommandRegistry`).
    Command(String),
    /// Nothing but the message.
    Message,
}

/// Written when a clickable item was clicked (or activated with `Enter` or `Space`).
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StatusItemClicked {
    /// The item's id.
    pub id: String,
}

/// An item of the status bar a host owns (see the [module](self)).
#[derive(Clone, Debug, PartialEq)]
pub struct StatusItem {
    id: String,
    icon: Option<Icon>,
    text: String,
    tone: StatusTone,
    tooltip: Option<Tooltip>,
    click: Option<StatusClick>,
    order: i32,
}

impl StatusItem {
    /// An item `id` showing `text`.
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            text: text.into(),
            tone: StatusTone::Neutral,
            tooltip: None,
            click: None,
            order: 0,
        }
    }

    /// The icon before the text.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The tone.
    pub fn tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }

    /// A tooltip: a title and a sentence.
    pub fn tooltip(mut self, title: impl Into<String>, body: impl Into<String>) -> Self {
        self.tooltip = Some(Tooltip::new(title).body(body));
        self
    }

    /// A full tooltip (with a shortcut or a link).
    pub fn tip(mut self, tip: Tooltip) -> Self {
        self.tooltip = Some(tip);
        self
    }

    /// A click opens `page`.
    pub fn opens(mut self, page: Panel) -> Self {
        self.click = Some(StatusClick::Page(page));
        self
    }

    /// A click runs the palette command `id`.
    pub fn runs(mut self, command: impl Into<String>) -> Self {
        self.click = Some(StatusClick::Command(command.into()));
        self
    }

    /// The item is a button that only writes [`StatusItemClicked`].
    pub fn clickable(mut self) -> Self {
        self.click = Some(StatusClick::Message);
        self
    }

    /// Where the item goes among the host's items: lower first (default 0; ties keep the order
    /// they were first set in).
    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// The id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The tone.
    pub fn tone_of(&self) -> StatusTone {
        self.tone
    }

    /// The icon that shows: the item's own, or the spinner of a busy item.
    fn shown_icon(&self) -> Option<Icon> {
        self.icon
            .or((self.tone == StatusTone::Busy).then_some(Icon::Busy))
    }
}

/// The host's status items (see the [module](self)).
#[derive(Resource, Default, Debug)]
pub struct HostStatus {
    items: Vec<StatusItem>,
    generation: u64,
}

impl HostStatus {
    /// Adds the item, or replaces the one with its id. Nothing happens if it is the same.
    pub fn set(&mut self, item: StatusItem) {
        match self.items.iter().position(|i| i.id == item.id) {
            Some(at) if self.items[at] == item => {}
            Some(at) => {
                self.items[at] = item;
                self.generation += 1;
            }
            None => {
                self.items.push(item);
                self.generation += 1;
            }
        }
    }

    /// Removes the item with this id (nothing if there is none).
    pub fn remove(&mut self, id: &str) {
        if let Some(at) = self.items.iter().position(|i| i.id == id) {
            self.items.remove(at);
            self.generation += 1;
        }
    }

    /// Removes every item.
    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.generation += 1;
        }
    }

    /// The item with this id.
    pub fn get(&self, id: &str) -> Option<&StatusItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The items, in the order they show.
    pub fn items(&self) -> impl Iterator<Item = &StatusItem> {
        self.sorted()
    }

    /// Moves with every real change: the shell's systems compare it, so a `set` of the same item
    /// every frame costs nothing.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn sorted(&self) -> impl Iterator<Item = &StatusItem> {
        let mut v: Vec<&StatusItem> = self.items.iter().collect();
        v.sort_by_key(|i| i.order);
        v.into_iter()
    }
}

/// The entity of a host item in the bar.
#[derive(Component, Clone, Debug)]
pub struct HostItem {
    /// The item's id.
    pub id: String,
    shown: StatusItem,
    icon: Entity,
    text: Entity,
}

/// Marks the spinning icon of a busy item.
#[derive(Component)]
pub struct HostSpinner;

/// The entities this module made, by item id, for the bar it made them in.
#[derive(Default)]
pub(crate) struct Synced {
    generation: u64,
    container: Option<Entity>,
    entities: HashMap<String, Entity>,
    order: Vec<Entity>,
}

fn tone_token(tone: StatusTone) -> bevy::feathers::theme::ThemeToken {
    match tone {
        StatusTone::Neutral => token::TEXT_SECONDARY,
        StatusTone::Ok => token::STATUS_SUCCESS,
        StatusTone::Warning => token::STATUS_WARNING,
        StatusTone::Error => token::STATUS_ERROR,
        StatusTone::Busy => token::TEXT_SECONDARY,
    }
}

fn icon_token(tone: StatusTone) -> bevy::feathers::theme::ThemeToken {
    match tone {
        StatusTone::Busy => token::ACCENT_TOOLS,
        t => tone_token(t),
    }
}

fn item_node() -> Node {
    Node {
        height: Val::Px(STATUS_H),
        align_items: AlignItems::Center,
        column_gap: Val::Px(6.0),
        padding: UiRect::horizontal(Val::Px(5.0)),
        flex_shrink: 0.0,
        border_radius: BorderRadius::all(Val::Px(4.0)),
        ..default()
    }
}

/// Makes the entity of an item (the first time it is seen).
fn spawn_item(
    commands: &mut Commands,
    theme: &PrismTheme,
    container: Entity,
    item: &StatusItem,
) -> Entity {
    let e = commands
        .spawn((
            item_node(),
            BackgroundColor(Color::NONE),
            Name::new(format!("status item {}", item.id)),
            tid(format!("shell.status.host.{}", item.id)),
            ChildOf(container),
        ))
        .id();
    let icon = commands
        .spawn((
            icon_text(
                theme,
                item.shown_icon().unwrap_or(Icon::Info),
                12.0,
                theme.color(icon_token(item.tone)),
            ),
            Node {
                display: if item.shown_icon().is_some() {
                    Display::Flex
                } else {
                    Display::None
                },
                ..default()
            },
            ChildOf(e),
        ))
        .id();
    let text = commands
        .spawn((
            label(
                theme,
                item.text.clone(),
                TextRole::Caption,
                tone_token(item.tone),
            ),
            ChildOf(e),
        ))
        .id();
    commands.entity(e).insert(HostItem {
        id: item.id.clone(),
        shown: item.clone(),
        icon,
        text,
    });
    apply_static(commands, e, icon, item, None);
    e
}

/// The parts of an item that are not text or color: the button, the tooltip, the spinner.
fn apply_static(
    commands: &mut Commands,
    e: Entity,
    icon: Entity,
    item: &StatusItem,
    before: Option<&StatusItem>,
) {
    if before.is_none_or(|b| b.click != item.click) {
        if item.click.is_some() {
            commands.entity(e).insert((
                ShellButton(ShellAction::HostItem(item.id.clone())),
                focusable(),
                EntityCursor::System(SystemCursorIcon::Pointer),
            ));
        } else {
            commands.entity(e).try_remove::<(
                ShellButton,
                bevy::input_focus::tab_navigation::TabIndex,
                bevy::feathers::focus::FocusIndicator,
                EntityCursor,
            )>();
            // The hover marker stays: `Hovered` is cheap and the hover style needs a button.
        }
    }
    if before.is_none_or(|b| b.tooltip != item.tooltip) {
        match &item.tooltip {
            Some(t) => {
                commands.entity(e).insert(t.clone());
            }
            None => {
                commands.entity(e).try_remove::<Tooltip>();
            }
        }
    }
    let spin = item.tone == StatusTone::Busy && item.icon.is_none();
    if before.is_none_or(|b| (b.tone == StatusTone::Busy && b.icon.is_none()) != spin) {
        if spin {
            commands.entity(icon).insert(HostSpinner);
        } else {
            commands
                .entity(icon)
                .try_remove::<HostSpinner>()
                .insert(UiTransform::default());
        }
    }
}

/// Makes, updates and removes the entities of the host's items. Runs when [`HostStatus`] really
/// changed (or the bar was made again).
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_items(
    status: Res<HostStatus>,
    ui: Res<InspectorUi>,
    theme: Res<PrismTheme>,
    bars: Query<&StatusItems>,
    mut views: Query<&mut HostItem>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut ink: Query<&mut TextColor>,
    mut local: Local<Synced>,
    mut commands: Commands,
) {
    let Some(shell) = ui.ui else { return };
    let Ok(bar) = bars.get(shell.status) else {
        return;
    };
    let container = bar.host_items();
    if local.container != Some(container) {
        // The bar was made again: the old entities went with it.
        *local = Synced {
            container: Some(container),
            ..default()
        };
    } else if local.generation == status.generation() {
        return;
    }
    local.generation = status.generation();

    // Gone.
    let live: Vec<&str> = status.items.iter().map(|i| i.id.as_str()).collect();
    local.entities.retain(|id, e| {
        let keep = live.contains(&id.as_str());
        if !keep {
            commands.entity(*e).try_despawn();
        }
        keep
    });
    // New and changed.
    let mut ordered = Vec::new();
    for item in status.sorted() {
        let e = match local.entities.get(&item.id) {
            Some(e) => *e,
            None => {
                let e = spawn_item(&mut commands, &theme, container, item);
                local.entities.insert(item.id.clone(), e);
                ordered.push(e);
                continue;
            }
        };
        ordered.push(e);
        let Ok(mut view) = views.get_mut(e) else {
            continue; // spawned last frame: its parts are not queryable yet, it is up to date
        };
        if view.shown == *item {
            continue;
        }
        let before = view.shown.clone();
        if before.text != item.text
            && let Ok(mut t) = texts.get_mut(view.text)
        {
            set(&mut t.0, item.text.clone());
        }
        if before.shown_icon() != item.shown_icon() {
            if let Ok(mut t) = texts.get_mut(view.icon)
                && let Some(i) = item.shown_icon()
            {
                set(&mut t.0, i.glyph().to_string());
            }
            if let Ok(mut n) = nodes.get_mut(view.icon) {
                set(
                    &mut n.display,
                    if item.shown_icon().is_some() {
                        Display::Flex
                    } else {
                        Display::None
                    },
                );
            }
        }
        if before.tone != item.tone {
            if let Ok(mut c) = ink.get_mut(view.icon) {
                set(&mut c.0, theme.color(icon_token(item.tone)));
            }
            if let Ok(mut c) = ink.get_mut(view.text) {
                set(&mut c.0, theme.color(tone_token(item.tone)));
            }
        }
        let icon = view.icon;
        apply_static(&mut commands, e, icon, item, Some(&before));
        view.shown = item.clone();
    }
    // The order of the children, only when it is not what it was.
    if local.order != ordered {
        commands.entity(container).replace_children(&ordered);
        local.order = ordered;
    }
    // An empty zone takes no room (and no gap).
    let want = if local.entities.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if let Ok(mut n) = nodes.get_mut(container) {
        set(&mut n.display, want);
    }
}

/// The hover look of a host item that is a button.
pub(crate) fn hover_items(
    theme: Res<PrismTheme>,
    mut items: Query<(&Hovered, &HostItem, &mut BackgroundColor), Changed<Hovered>>,
) {
    for (h, view, mut bg) in &mut items {
        let lit = h.get() && view.shown.click.is_some();
        set(
            &mut bg.0,
            if lit {
                theme.color(token::SURFACE_HIGH)
            } else {
                Color::NONE
            },
        );
    }
}

/// Turns the spinners and keeps the loop drawing while one is on screen (one turn in 0.8 s).
/// Under `reduce_motion` the spinner is still and the loop is not asked for anything.
pub(crate) fn spin(
    theme: Res<PrismTheme>,
    time: Res<Time<Real>>,
    mut spinners: Query<&mut UiTransform, With<HostSpinner>>,
    mut redraw: MessageWriter<RequestRedraw>,
    wake: Option<ResMut<crate::wake::WakeLog>>,
) {
    if theme.reduce_motion || spinners.is_empty() {
        return;
    }
    let turn = (time.elapsed_secs() / 0.8).fract() * std::f32::consts::TAU;
    for mut t in &mut spinners {
        t.rotation = Rot2::radians(turn);
    }
    redraw.write(RequestRedraw);
    if let Some(mut w) = wake {
        w.count_shell_redraw();
    }
}

/// A click on a host item: the message, and what the item asked for.
pub(crate) fn clicked(world: &mut World, id: &str) {
    let click = world
        .resource::<HostStatus>()
        .get(id)
        .and_then(|i| i.click.clone());
    let Some(click) = click else { return };
    world.write_message(StatusItemClicked { id: id.to_string() });
    match click {
        StatusClick::Page(p) => super::show_panel(world, p),
        StatusClick::Command(c) => {
            if !super::commands::run_by_id(world, &c) {
                warn!("status item {id}: no command {c:?}");
            }
        }
        StatusClick::Message => {}
    }
}

/// Registers what the host items need.
pub(crate) fn build(app: &mut App) {
    app.init_resource::<HostStatus>()
        .add_message::<StatusItemClicked>()
        .add_message::<RequestRedraw>();
}
