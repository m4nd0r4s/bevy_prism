//! `ContextMenu` (`docs/ux-overhaul-proposal.md` §3.5): one primitive with entries
//! `{ icon, label, shortcut, enabled, checked, submenu }`, opened **at the pointer** by a secondary
//! click or at the focused control by `Menu` or `Shift+F10`, clamped to the window (a list of
//! placements, spike (b)), keyboard navigable and closed by `Esc` or a press outside.
//!
//! It is **spawned on open and despawned on close**: a scrim that eats the outside press, a
//! 1 px anchor at the pointer (or the box of the control, for a dropdown), the `Popover` menu and
//! one row per entry (a row, an icon, a label and a shortcut: **4 entities per entry**, no
//! observer per entry). Everything that reacts is a global observer keyed on [`MenuRow`],
//! [`MenuRoot`] or [`MenuScrim`].
//!
//! Choosing an entry triggers [`MenuChosen`] on the control the menu was opened for. The same
//! machinery is the **dropdown list** of an [`EnumField`](super::choice) with more than four
//! options (with a search field above it from nine).

use std::borrow::Cow;
use std::sync::Arc;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::picking::events::{PointerClick, PointerOver, PointerPress};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle};
use bevy::ui_widgets::TextInput;
use bevy::ui_widgets::popover::{Popover, PopoverAlign, PopoverPlacement, PopoverSide};

use super::common::{inert, tid};
use super::tooltip::screen_rect;
use crate::fonts::Icon;
use crate::theme::{Elevation, PrismTheme, TextRole, box_shadow, token};

/// A menu entry.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    /// What [`MenuChosen`] reports.
    pub id: Cow<'static, str>,
    /// The icon, in a 14 px column.
    pub icon: Option<Icon>,
    /// The text.
    pub label: String,
    /// The shortcut, right-aligned (`⌘C`).
    pub shortcut: Option<String>,
    /// A disabled entry is dimmed and cannot be chosen.
    pub enabled: bool,
    /// A check mark in the icon column.
    pub checked: bool,
    /// A submenu, opened by `Enter` or `Right`; the entry then shows a chevron.
    pub submenu: Vec<MenuItem>,
}

impl MenuEntry {
    /// An entry.
    pub fn new(id: impl Into<Cow<'static, str>>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            label: label.into(),
            shortcut: None,
            enabled: true,
            checked: false,
            submenu: Vec::new(),
        }
    }

    /// With an icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// With a shortcut.
    pub fn shortcut(mut self, s: impl Into<String>) -> Self {
        self.shortcut = Some(s.into());
        self
    }

    /// Disabled.
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// Checked.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    /// With a submenu.
    pub fn submenu(mut self, items: Vec<MenuItem>) -> Self {
        self.submenu = items;
        self
    }
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    /// An entry.
    Entry(MenuEntry),
    /// A divider.
    Separator,
}

impl From<MenuEntry> for MenuItem {
    fn from(e: MenuEntry) -> Self {
        MenuItem::Entry(e)
    }
}

/// The menu of a control: a secondary click on it (or anything under it) opens it.
#[derive(Component, Clone, Debug)]
pub struct ContextMenu(pub Arc<Vec<MenuItem>>);

impl ContextMenu {
    /// A menu of `items`.
    pub fn new(items: Vec<MenuItem>) -> Self {
        Self(Arc::new(items))
    }
}

/// Triggered on the control a menu was opened for when an entry is chosen.
#[derive(EntityEvent, Clone, Debug)]
pub struct MenuChosen {
    /// The control.
    #[event_target]
    pub entity: Entity,
    /// The entry's id.
    pub id: Cow<'static, str>,
    /// The entry's position among the items (separators count).
    pub index: usize,
}

/// Where a menu opens.
#[derive(Clone, Copy, Debug)]
pub enum MenuOrigin {
    /// At a point, in UI px (the pointer): its top-left corner is the point.
    Point(Vec2),
    /// Under a box, in UI px (a dropdown, the Menu key): as wide as the box at least.
    Below(Rect),
    /// Beside a box (a submenu).
    Beside(Rect),
}

/// What to open.
#[derive(Clone, Debug)]
pub struct MenuSpec {
    /// The items.
    pub items: Arc<Vec<MenuItem>>,
    /// A search field above the list that filters the entries.
    pub search: bool,
}

/// The full-window layer under the menu that takes the press outside it.
#[derive(Component)]
pub struct MenuScrim;

/// The anchor node a menu hangs under.
#[derive(Component)]
pub struct MenuAnchor;

/// An open menu.
#[derive(Component, Clone, Debug)]
pub struct MenuRoot {
    /// The control it was opened for.
    pub target: Entity,
    /// What it shows.
    pub items: Arc<Vec<MenuItem>>,
    rows: Vec<Entity>,
    /// The highlighted item.
    pub highlighted: Option<usize>,
    restore_focus: Option<Entity>,
    /// A submenu's parent menu.
    pub parent: Option<Entity>,
    child: Option<Entity>,
    search: Option<Entity>,
    anchor: Entity,
}

/// A row of an open menu.
#[derive(Component, Clone, Copy, Debug)]
pub struct MenuRow {
    menu: Entity,
    index: usize,
}

/// Whether any menu is open.
pub fn is_open(world: &mut World) -> bool {
    world
        .query_filtered::<(), With<MenuRoot>>()
        .iter(world)
        .next()
        .is_some()
}

/// Whether any menu is open, from a shared reference to the world (for a test or a status line).
pub fn is_open_in(world: &World) -> bool {
    world
        .try_query_filtered::<(), With<MenuRoot>>()
        .is_some_and(|mut q| q.iter(world).next().is_some())
}

fn pointer_placements() -> Vec<PopoverPlacement> {
    let mut v = Vec::new();
    for side in [PopoverSide::Bottom, PopoverSide::Top] {
        for align in [PopoverAlign::Start, PopoverAlign::End] {
            v.push(PopoverPlacement {
                side,
                align,
                gap: 0.0,
            });
        }
    }
    v
}

fn below_placements() -> Vec<PopoverPlacement> {
    let mut v = pointer_placements();
    for p in &mut v {
        p.gap = 2.0;
    }
    v
}

fn beside_placements() -> Vec<PopoverPlacement> {
    [PopoverSide::Right, PopoverSide::Left]
        .into_iter()
        .map(|side| PopoverPlacement {
            side,
            align: PopoverAlign::Start,
            gap: 2.0,
        })
        .collect()
}

/// Opens a menu for `target` at `origin`. A menu that is already open closes first (unless this
/// one is a submenu of it).
pub fn open_menu(
    world: &mut World,
    target: Entity,
    spec: MenuSpec,
    origin: MenuOrigin,
    parent: Option<Entity>,
) -> Option<Entity> {
    let theme = world.get_resource::<PrismTheme>()?.clone();
    if parent.is_none() {
        close_all(world, false);
    }
    let restore_focus = match parent {
        Some(p) => world.get::<MenuRoot>(p).and_then(|m| m.restore_focus),
        None => world.get_resource::<InputFocus>().and_then(InputFocus::get),
    };
    // The scrim (once per menu chain).
    if parent.is_none() {
        world.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: vw(100),
                height: vh(100),
                ..default()
            },
            GlobalZIndex(crate::theme::layer::MENU_SCRIM),
            MenuScrim,
            tid("menu.scrim"),
            Name::new("menu scrim"),
        ));
    }
    let (anchor_rect, placements, min_width) = match origin {
        MenuOrigin::Point(p) => (
            Rect::new(p.x, p.y - 1.0, p.x + 1.0, p.y),
            pointer_placements(),
            210.0,
        ),
        MenuOrigin::Below(r) => (r, below_placements(), r.width().max(160.0)),
        MenuOrigin::Beside(r) => (r, beside_placements(), 190.0),
    };
    let anchor = world
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(anchor_rect.min.x),
                top: Val::Px(anchor_rect.min.y),
                width: Val::Px(anchor_rect.width()),
                height: Val::Px(anchor_rect.height()),
                ..default()
            },
            GlobalZIndex(crate::theme::layer::MENU + i32::from(parent.is_some())),
            inert(),
            MenuAnchor,
        ))
        .id();
    let root = world
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(min_width),
                max_height: vh(70),
                padding: UiRect::all(Val::Px(5.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(9.0)),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            Popover {
                positions: placements,
                window_margin: 6.0,
            },
            tid(if parent.is_some() { "menu.sub" } else { "menu" }),
            ChildOf(anchor),
            Name::new("context menu"),
        ))
        .id();
    if let Some(shadow) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        world.entity_mut(root).insert(shadow);
    }
    let (rows, search) = build_body(world, &theme, root, &spec);
    world.entity_mut(root).insert(MenuRoot {
        target,
        items: spec.items.clone(),
        rows,
        highlighted: None,
        restore_focus,
        parent,
        child: None,
        search,
        anchor,
    });
    if let Some(p) = parent
        && let Some(mut pm) = world.get_mut::<MenuRoot>(p)
    {
        pm.child = Some(root);
    }
    // The menu takes the keyboard (the search field, if there is one).
    world
        .resource_mut::<InputFocus>()
        .set(search.unwrap_or(root), FocusCause::Navigated);
    if search.is_none() {
        // First entry highlighted for the keyboard: only once the user presses a key.
    }
    Some(root)
}

/// Spawns the search field and the rows of a menu under `root`: `(rows, search input)`.
fn build_body(
    world: &mut World,
    theme: &PrismTheme,
    root: Entity,
    spec: &MenuSpec,
) -> (Vec<Entity>, Option<Entity>) {
    let m = theme.metrics();
    // A search field above the entries.
    let search = spec.search.then(|| {
        let field = world
            .spawn((
                Node {
                    height: Val::Px(m.field),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                    margin: UiRect::bottom(Val::Px(4.0)),
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(theme.color(token::FIELD_BG)),
                ChildOf(root),
            ))
            .id();
        world.spawn((
            Text::new(Icon::Search.glyph().to_string()),
            theme.icon(14.0),
            crate::fonts::ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            ChildOf(field),
        ));
        world
            .spawn((
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
                TextInput,
                EditableText::new(""),
                theme.text(TextRole::Small),
                LineHeight::Px(m.field - 2.0),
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
                tid("menu.search"),
                ChildOf(field),
            ))
            .id()
    });
    // The rows.
    let any_icon = spec.items.iter().any(|i| match i {
        MenuItem::Entry(e) => e.icon.is_some() || e.checked,
        MenuItem::Separator => false,
    });
    let mut rows = Vec::new();
    for (index, item) in spec.items.iter().enumerate() {
        match item {
            MenuItem::Separator => {
                rows.push(
                    world
                        .spawn((
                            Node {
                                height: Val::Px(1.0),
                                margin: UiRect::axes(Val::Px(2.0), Val::Px(4.0)),
                                flex_shrink: 0.0,
                                ..default()
                            },
                            BackgroundColor(theme.color(token::BORDER_DEFAULT)),
                            inert(),
                            ChildOf(root),
                        ))
                        .id(),
                );
            }
            MenuItem::Entry(e) => {
                let ink = if e.enabled {
                    token::TEXT_PRIMARY
                } else {
                    token::TEXT_DISABLED
                };
                let row = world
                    .spawn((
                        Node {
                            height: Val::Px(m.row),
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(9.0),
                            padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                            border_radius: BorderRadius::all(Val::Px(5.0)),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                        MenuRow { menu: root, index },
                        tid(format!("menu.{}", e.id)),
                        ChildOf(root),
                    ))
                    .id();
                if any_icon {
                    let glyph = if e.checked { Some(Icon::Check) } else { e.icon };
                    world.spawn((
                        Text::new(glyph.map(|g| g.glyph().to_string()).unwrap_or_default()),
                        theme.icon(14.0),
                        crate::fonts::ICON_LINE_HEIGHT,
                        TextColor(theme.color(if e.enabled {
                            token::TEXT_SECONDARY
                        } else {
                            token::TEXT_DISABLED
                        })),
                        Node {
                            width: Val::Px(14.0),
                            ..default()
                        },
                        inert(),
                        ChildOf(row),
                    ));
                }
                world.spawn((
                    Text::new(e.label.clone()),
                    theme.text(TextRole::Body),
                    TextColor(theme.color(ink)),
                    TextLayout {
                        linebreak: LineBreak::NoWrap,
                        ..default()
                    },
                    inert(),
                    ChildOf(row),
                ));
                let tail = if !e.submenu.is_empty() {
                    Some((Icon::ChevronRight.glyph().to_string(), true))
                } else {
                    e.shortcut.clone().map(|s| (s, false))
                };
                if let Some((text, is_icon)) = tail {
                    world.spawn((
                        Text::new(text),
                        if is_icon {
                            theme.icon(12.0)
                        } else {
                            theme.text(TextRole::MonoSmall)
                        },
                        TextColor(theme.color(token::TEXT_TERTIARY)),
                        Node {
                            margin: UiRect::left(Val::Auto),
                            ..default()
                        },
                        inert(),
                        ChildOf(row),
                    ));
                }
                rows.push(row);
            }
        }
    }
    (rows, search)
}

/// A menu drawn in place (not a popup): the gallery and the docs show a menu without opening one.
/// `highlight` is the entry drawn as hovered.
pub fn spawn_menu_preview(
    world: &mut World,
    parent: Entity,
    items: Arc<Vec<MenuItem>>,
    highlight: Option<usize>,
) -> Option<Entity> {
    let theme = world.get_resource::<PrismTheme>()?.clone();
    let root = world
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Px(228.0),
                padding: UiRect::all(Val::Px(5.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(9.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            ChildOf(parent),
            Name::new("context menu preview"),
        ))
        .id();
    if let Some(shadow) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        world.entity_mut(root).insert(shadow);
    }
    let spec = MenuSpec {
        items,
        search: false,
    };
    let (rows, _) = build_body(world, &theme, root, &spec);
    if let Some(h) = highlight.and_then(|i| rows.get(i)) {
        // The rows of a preview answer nothing: strip the marker the observers look for.
        world
            .entity_mut(*h)
            .insert(BackgroundColor(theme.color_a(token::ACCENT_GRAPH, 0.2)));
    }
    for r in rows {
        world.entity_mut(r).remove::<MenuRow>();
        world.entity_mut(r).insert(Pickable::IGNORE);
    }
    Some(root)
}

/// Closes every menu and the scrim; focus returns to what had it before the menu opened.
pub fn close_all(world: &mut World, restore: bool) {
    let mut q = world.query_filtered::<Entity, Or<(With<MenuScrim>, With<MenuAnchor>)>>();
    let doomed: Vec<Entity> = q.iter(world).collect();
    let mut focus = None;
    let mut roots = world.query::<&MenuRoot>();
    for r in roots.iter(world) {
        if r.parent.is_none() {
            focus = r.restore_focus;
        }
    }
    for e in doomed {
        if let Ok(e) = world.get_entity_mut(e) {
            e.despawn();
        }
    }
    if restore {
        if let Some(f) = focus
            && world.get_entity(f).is_ok()
        {
            world
                .resource_mut::<InputFocus>()
                .set(f, FocusCause::Navigated);
        } else {
            world.resource_mut::<InputFocus>().clear();
        }
    }
}

fn close_child(world: &mut World, menu: Entity) {
    let Some(child) = world.get::<MenuRoot>(menu).and_then(|m| m.child) else {
        return;
    };
    close_child(world, child);
    let anchor = world.get::<MenuRoot>(child).map(|m| m.anchor);
    if let Some(a) = anchor
        && let Ok(a) = world.get_entity_mut(a)
    {
        a.despawn();
    }
    if let Some(mut m) = world.get_mut::<MenuRoot>(menu) {
        m.child = None;
    }
}

fn entry_at(menu: &MenuRoot, index: usize) -> Option<&MenuEntry> {
    match menu.items.get(index)? {
        MenuItem::Entry(e) => Some(e),
        MenuItem::Separator => None,
    }
}

/// Moves the highlight to `index` (`None` clears it), and closes a submenu of another entry.
fn set_highlight(world: &mut World, menu: Entity, index: Option<usize>) {
    let Some(theme) = world.get_resource::<PrismTheme>().cloned() else {
        return;
    };
    let Some(m) = world.get::<MenuRoot>(menu).cloned() else {
        return;
    };
    if m.highlighted == index {
        return;
    }
    if m.child.is_some() {
        close_child(world, menu);
    }
    for (i, row) in m.rows.iter().enumerate() {
        let on = index == Some(i);
        if let Some(mut bg) = world.get_mut::<BackgroundColor>(*row) {
            let want = if on {
                theme.color_a(token::ACCENT_GRAPH, 0.2)
            } else {
                Color::NONE
            };
            if bg.0 != want {
                bg.0 = want;
            }
        }
    }
    if let Some(mut mm) = world.get_mut::<MenuRoot>(menu) {
        mm.highlighted = index;
    }
}

/// The next enabled entry from `from` in direction `dir` (wrapping), among the visible rows.
fn next_entry(world: &World, menu: &MenuRoot, from: Option<usize>, dir: i32) -> Option<usize> {
    let n = menu.items.len() as i32;
    if n == 0 {
        return None;
    }
    let mut i = from.map_or(if dir > 0 { -1 } else { n }, |f| f as i32);
    for _ in 0..n {
        i = (i + dir).rem_euclid(n);
        let idx = i as usize;
        let visible = world
            .get::<Node>(menu.rows[idx])
            .is_none_or(|nd| nd.display != Display::None);
        if visible && entry_at(menu, idx).is_some_and(|e| e.enabled) {
            return Some(idx);
        }
    }
    None
}

/// Chooses an entry: a submenu opens, anything else closes the menus and tells the target.
fn activate(world: &mut World, menu: Entity, index: usize) {
    let Some(m) = world.get::<MenuRoot>(menu).cloned() else {
        return;
    };
    let Some(entry) = entry_at(&m, index).cloned() else {
        return;
    };
    if !entry.enabled {
        return;
    }
    if !entry.submenu.is_empty() {
        close_child(world, menu);
        let Some(row) = m.rows.get(index).copied() else {
            return;
        };
        let rect = {
            let Some(c) = world.get::<ComputedNode>(row) else {
                return;
            };
            let Some(t) = world.get::<UiGlobalTransform>(row) else {
                return;
            };
            screen_rect(c, t)
        };
        let spec = MenuSpec {
            items: Arc::new(entry.submenu.clone()),
            search: false,
        };
        if let Some(child) = open_menu(world, m.target, spec, MenuOrigin::Beside(rect), Some(menu))
        {
            let first = world
                .get::<MenuRoot>(child)
                .cloned()
                .and_then(|c| next_entry(world, &c, None, 1));
            set_highlight(world, child, first);
            if let Some(mut mm) = world.get_mut::<MenuRoot>(menu) {
                mm.highlighted = Some(index);
            }
        }
        return;
    }
    let target = m.target;
    close_all(world, true);
    world.trigger(MenuChosen {
        entity: target,
        id: entry.id,
        index,
    });
}

// ---- observers ----------------------------------------------------------------------------------

/// A secondary press on a control with a [`ContextMenu`] opens it at the pointer.
pub(super) fn on_secondary_press(
    mut ev: On<PointerPress>,
    menus: Query<&ContextMenu>,
    ui_scale: Res<UiScale>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Secondary {
        return;
    }
    let Ok(menu) = menus.get(ev.entity) else {
        return;
    };
    // The innermost control with a menu answers; the press does not bubble to an outer one.
    ev.propagate(false);
    let target = ev.entity;
    let at = ev.pointer.position / ui_scale.0;
    let items = menu.0.clone();
    commands.queue(move |w: &mut World| {
        open_menu(
            w,
            target,
            MenuSpec {
                items,
                search: false,
            },
            MenuOrigin::Point(at),
            None,
        );
    });
}

/// `Menu` or `Shift+F10` on a focused control inside a [`ContextMenu`] opens it under the control.
pub(super) fn on_menu_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    menus: Query<&ContextMenu>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(menu) = menus.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let is_menu_key =
        ev.input.logical_key == Key::ContextMenu || (ev.input.logical_key == Key::F10 && shift);
    if !is_menu_key {
        return;
    }
    ev.propagate(false);
    let from = ev.original_event_target();
    let Ok((c, t)) = nodes.get(from) else {
        return;
    };
    let rect = screen_rect(c, t);
    let at = Rect::new(rect.min.x, rect.max.y - 1.0, rect.min.x + 1.0, rect.max.y);
    let items = menu.0.clone();
    commands.queue(move |w: &mut World| {
        open_menu(
            w,
            hop,
            MenuSpec {
                items,
                search: false,
            },
            MenuOrigin::Point(Vec2::new(at.min.x, at.max.y)),
            None,
        );
    });
}

/// A press on the scrim closes the menus (and does not click through).
pub(super) fn on_scrim_press(
    mut ev: On<PointerPress>,
    scrims: Query<(), With<MenuScrim>>,
    mut commands: Commands,
) {
    if !scrims.contains(ev.entity) {
        return;
    }
    ev.propagate(false);
    commands.queue(|w: &mut World| close_all(w, true));
}

pub(super) fn on_row_over(ev: On<PointerOver>, rows: Query<&MenuRow>, mut commands: Commands) {
    let Ok(row) = rows.get(ev.entity) else {
        return;
    };
    let (menu, index) = (row.menu, row.index);
    commands.queue(move |w: &mut World| {
        let enabled = w
            .get::<MenuRoot>(menu)
            .is_some_and(|m| entry_at(m, index).is_some_and(|e| e.enabled));
        if enabled {
            set_highlight(w, menu, Some(index));
        }
    });
}

pub(super) fn on_row_click(
    mut ev: On<PointerClick>,
    rows: Query<&MenuRow>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(row) = rows.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let (menu, index) = (row.menu, row.index);
    commands.queue(move |w: &mut World| activate(w, menu, index));
}

/// The keyboard of an open menu: arrows, `Home`, `End`, `Enter`, `Space`, `Right`, `Left`, `Esc`.
pub(super) fn on_menu_navigation(
    mut ev: On<FocusedInput<KeyboardInput>>,
    menus: Query<&MenuRoot>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(menu) = menus.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    let key = ev.input.logical_key.clone();
    let searching = menu.search.is_some();
    let (highlighted, parent) = (menu.highlighted, menu.parent);
    let handled = match key {
        Key::Escape => {
            commands.queue(move |w: &mut World| match parent {
                Some(p) => {
                    close_child(w, p);
                    focus_menu(w, p);
                }
                None => close_all(w, true),
            });
            true
        }
        Key::ArrowDown | Key::ArrowUp => {
            let dir = if key == Key::ArrowDown { 1 } else { -1 };
            commands.queue(move |w: &mut World| {
                if let Some(m) = w.get::<MenuRoot>(hop).cloned() {
                    let next = next_entry(w, &m, m.highlighted, dir);
                    set_highlight(w, hop, next);
                }
            });
            true
        }
        Key::Home | Key::End if !searching => {
            let dir = if key == Key::Home { 1 } else { -1 };
            commands.queue(move |w: &mut World| {
                if let Some(m) = w.get::<MenuRoot>(hop).cloned() {
                    let next = next_entry(w, &m, None, dir);
                    set_highlight(w, hop, next);
                }
            });
            true
        }
        Key::Enter | Key::Space if !(searching && key == Key::Space) => {
            commands.queue(move |w: &mut World| {
                let pick = w.get::<MenuRoot>(hop).cloned().and_then(|m| {
                    m.highlighted.or_else(|| {
                        // Typing in the search field and pressing Enter picks the first match.
                        if m.search.is_some() {
                            next_entry(w, &m, None, 1)
                        } else {
                            None
                        }
                    })
                });
                if let Some(i) = pick {
                    activate(w, hop, i);
                }
            });
            true
        }
        Key::ArrowRight => {
            if highlighted.is_some_and(|h| entry_at(menu, h).is_some_and(|e| !e.submenu.is_empty()))
            {
                let h = highlighted.unwrap_or_default();
                commands.queue(move |w: &mut World| activate(w, hop, h));
            }
            true
        }
        Key::ArrowLeft if parent.is_some() => {
            let p = parent.unwrap_or(hop);
            commands.queue(move |w: &mut World| {
                close_child(w, p);
                focus_menu(w, p);
            });
            true
        }
        _ => false,
    };
    if handled {
        ev.propagate(false);
    }
}

fn focus_menu(world: &mut World, menu: Entity) {
    let target = world
        .get::<MenuRoot>(menu)
        .map(|m| m.search.unwrap_or(menu))
        .unwrap_or(menu);
    world
        .resource_mut::<InputFocus>()
        .set(target, FocusCause::Navigated);
}

/// `Up` and `Down` in the search field of a menu: the text input consumes them, so they never
/// bubble to the menu root and are answered on the field's own hop.
pub(super) fn on_search_arrows(
    ev: On<FocusedInput<KeyboardInput>>,
    menus: Query<(Entity, &MenuRoot)>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    if ev.input.state != ButtonState::Pressed || ev.original_event_target() != hop {
        return;
    }
    let dir = match ev.input.logical_key {
        Key::ArrowDown => 1,
        Key::ArrowUp => -1,
        _ => return,
    };
    for (menu, m) in &menus {
        if m.search == Some(hop) {
            commands.queue(move |w: &mut World| {
                if let Some(m) = w.get::<MenuRoot>(menu).cloned() {
                    let next = next_entry(w, &m, m.highlighted, dir);
                    set_highlight(w, menu, next);
                }
            });
        }
    }
}

/// The filter of a search field: rows whose label does not contain the text (case-insensitive) are hidden, and the
/// highlight moves to the first that matches.
pub(super) fn filter_search(
    mut menus: Query<(Entity, &mut MenuRoot)>,
    texts: Query<&EditableText>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
    mut last: Local<std::collections::HashMap<Entity, String>>,
) {
    for (menu_e, menu) in &mut menus {
        let Some(search) = menu.search else {
            continue;
        };
        let Ok(t) = texts.get(search) else {
            continue;
        };
        let needle = t.value().to_string().to_lowercase();
        if last.get(&menu_e).is_some_and(|l| *l == needle) {
            continue;
        }
        last.insert(menu_e, needle.clone());
        let mut first = None;
        for (i, item) in menu.items.iter().enumerate() {
            let row = menu.rows[i];
            let show = match item {
                MenuItem::Entry(e) => e.label.to_lowercase().contains(&needle),
                MenuItem::Separator => needle.is_empty(),
            };
            if let Ok(mut n) = nodes.get_mut(row) {
                let d = if show { Display::Flex } else { Display::None };
                if n.display != d {
                    n.display = d;
                }
            }
            if show
                && first.is_none()
                && let MenuItem::Entry(e) = item
                && e.enabled
            {
                first = Some(i);
            }
        }
        commands.queue(move |w: &mut World| {
            if let Some(mut m) = w.get_mut::<MenuRoot>(menu_e) {
                m.highlighted = None;
            }
            set_highlight(w, menu_e, first);
        });
    }
    last.retain(|e, _| menus.contains(*e));
}
