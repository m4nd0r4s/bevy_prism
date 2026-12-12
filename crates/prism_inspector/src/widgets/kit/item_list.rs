//! `ItemList`: the list at the top of the Materials and Particles panels (§5.2, mockup
//! `materials_panel`): a **filter field**, **chips** (`All 5`, `Surface 2`, `Modified 1`) and rows
//! with an icon, a name, the file as a second line, a type badge and a dot when the item has
//! unsaved edits.
//!
//! Only the visible slots exist (a fixed pool, like the virtual table): the host sets
//! [`ItemList::rows`] and [`ItemList::selected`] (a write that changes nothing marks nothing), the
//! list filters and shows a window of them, scrolls with the wheel and answers a click or `Enter`
//! with [`ItemPicked`] carrying the index in the host's own order.

use std::borrow::Cow;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::MouseScrollUnit;
use bevy::input_focus::FocusedInput;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::{PointerClick, PointerScroll};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use bevy::window::SystemCursorIcon;

use super::chip::{ChipButton, spawn_chip_button};
use super::common::{focusable, inert, set, tid};
use super::search::{SearchChanged, spawn_search_field};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};

/// A row whose `tags` has this bit is a **group header**: it labels the rows after it, is not counted
/// by the chips, cannot be picked, and shows only while a row of its group does.
pub const HEADER: u32 = 1 << 31;

/// A row of the list, as the host describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemRow {
    /// The name.
    pub label: String,
    /// The second line: the file (or `(code)`).
    pub path: String,
    /// The type badge (`Surface`, `Standard`).
    pub badge: String,
    /// The item has unsaved edits: the dot.
    pub dirty: bool,
    /// The glyph in front of the name.
    pub icon: Icon,
    /// Which chips the row belongs to: bit `i` is chip `i` (the first chip, `All`, takes every
    /// row whatever its tags).
    pub tags: u32,
}

/// A filter chip: its label and the tag bit it selects (`None`: every row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemChip {
    /// A stable name (`surface`) for the `TestId`.
    pub id: &'static str,
    /// The label (the count is added).
    pub label: &'static str,
    /// The tag bit; `None` is `All`.
    pub tag: Option<u32>,
}

/// The list.
#[derive(Component, Clone, Debug)]
pub struct ItemList {
    /// The rows, in the host's order.
    pub rows: Vec<ItemRow>,
    /// The selected row (an index into [`ItemList::rows`]).
    pub selected: Option<usize>,
    /// The chips.
    pub chips: Vec<ItemChip>,
    /// The chip that is on.
    pub chip: usize,
    /// The filter text.
    pub search: String,
    /// The first filtered row shown.
    pub first: usize,
    /// How many rows are shown at most.
    pub visible: usize,
    /// The pillar whose accent marks the selected row and the chip that is on.
    pub pillar: Pillar,
    /// The name of what the list holds, for the empty line (`materials`).
    pub noun: &'static str,
    search_field: Entity,
    chip_buttons: Vec<Entity>,
    slots: Vec<Slot>,
    note: Entity,
    /// The host index each slot shows, after the last update.
    shown: Vec<Option<usize>>,
    dirty: bool,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    row: Entity,
    icon: Entity,
    name: Entity,
    path: Entity,
    badge: Entity,
    badge_text: Entity,
    dot: Entity,
}

impl ItemList {
    /// Replaces the rows and the selection when they differ (a write that changes nothing marks
    /// nothing, so the list updates only when the model did).
    pub fn set(&mut self, rows: &[ItemRow], selected: Option<usize>) {
        if self.rows != rows {
            self.rows = rows.to_vec();
            self.dirty = true;
        }
        if self.selected != selected {
            self.selected = selected;
            self.dirty = true;
            self.reveal_selected();
        }
    }

    /// Scrolls the window so the selected row is in it (the host selected something below the
    /// fold: a texture picked from the scene, an error opened from a toast).
    fn reveal_selected(&mut self) {
        let Some(sel) = self.selected else {
            return;
        };
        if self.visible == 0 {
            return;
        }
        let Some(pos) = self.filtered().iter().position(|&i| i == sel) else {
            return;
        };
        if pos < self.first {
            self.first = pos;
        } else if pos >= self.first + self.visible {
            self.first = pos + 1 - self.visible;
        }
    }

    /// The filter field.
    pub fn search_field(&self) -> Entity {
        self.search_field
    }

    /// The chip buttons.
    pub fn chip_buttons(&self) -> &[Entity] {
        &self.chip_buttons
    }

    /// The row entity of slot `i`.
    pub fn slot_row(&self, i: usize) -> Option<Entity> {
        self.slots.get(i).map(|s| s.row)
    }

    /// The host indices shown now, slot by slot.
    pub fn shown(&self) -> &[Option<usize>] {
        &self.shown
    }

    /// The note under the rows ("No match for …").
    pub fn note(&self) -> Entity {
        self.note
    }

    fn matches(&self, row: &ItemRow) -> bool {
        let chip_ok = self
            .chips
            .get(self.chip)
            .and_then(|c| c.tag)
            .is_none_or(|bit| row.tags & bit != 0);
        let needle = self.search.trim();
        chip_ok
            && (needle.is_empty()
                || super::details::fuzzy(needle, &row.label)
                || super::details::fuzzy(needle, &row.path))
    }

    /// The host indices that pass the chip and the filter (a group header passes with a row of its
    /// group).
    pub fn filtered(&self) -> Vec<usize> {
        let is_header = |r: &ItemRow| r.tags & HEADER != 0;
        let mut out: Vec<usize> = Vec::new();
        // A header waits for the first row of its group that passes.
        let mut pending: Option<usize> = None;
        for (i, r) in self.rows.iter().enumerate() {
            if is_header(r) {
                pending = Some(i);
            } else if self.matches(r) {
                if let Some(h) = pending.take() {
                    out.push(h);
                }
                out.push(i);
            }
        }
        out
    }

    /// Whether row `i` is a group header.
    pub fn is_header(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|r| r.tags & HEADER != 0)
    }

    fn max_first(&self, n: usize) -> usize {
        n.saturating_sub(self.visible)
    }
}

/// A row was chosen (a click, `Enter`): the index in the host's order.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct ItemPicked {
    /// The list.
    #[event_target]
    pub entity: Entity,
    /// The index into [`ItemList::rows`].
    pub index: usize,
    /// The row was **activated**: a double click, `Enter` or `Space` (an arrow key or a single
    /// click only selects).
    pub activate: bool,
}

/// A slot's row.
#[derive(Component, Clone, Copy, Debug)]
pub struct ItemSlot {
    list: Entity,
    slot: usize,
}

/// A chip of the list.
#[derive(Component, Clone, Copy, Debug)]
pub struct ItemChipOf {
    list: Entity,
    index: usize,
}

/// The height of a row at the density in use.
pub fn row_height(theme: &PrismTheme) -> f32 {
    theme.metrics().field + 10.0
}

/// Spawns a list under `parent`.
#[allow(clippy::too_many_arguments)]
pub fn spawn_item_list(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    pillar: Pillar,
    chips: Vec<ItemChip>,
    visible: usize,
    noun: &'static str,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                flex_shrink: 0.0,
                row_gap: Val::Px(6.0),
                padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(10.0), Val::Px(8.0)),
                ..default()
            },
            tid(id.clone()),
            ChildOf(parent),
            Name::new("item list"),
        ))
        .id();
    let search_field = spawn_search_field(
        commands,
        theme,
        root,
        format!("{id}.search"),
        &format!("Filter {noun}"),
    );
    commands.entity(search_field).try_insert(Node {
        height: Val::Px(theme.metrics().field + 2.0),
        align_items: AlignItems::Center,
        column_gap: Val::Px(7.0),
        padding: UiRect::axes(Val::Px(9.0), Val::Px(0.0)),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(super::common::FIELD_RADIUS + 2.0)),
        width: Val::Percent(100.0),
        ..default()
    });
    let chip_row = commands
        .spawn((
            Node {
                column_gap: Val::Px(6.0),
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let mut chip_buttons = Vec::new();
    for (i, c) in chips.iter().enumerate() {
        let e = spawn_chip_button(
            commands,
            theme,
            chip_row,
            format!("{id}.chip.{}", c.id),
            c.label,
            None,
            i == 0,
        );
        commands.entity(e).try_insert(ItemChipOf {
            list: root,
            index: i,
        });
        chip_buttons.push(e);
    }
    let body = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                overflow: Overflow::clip(),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_BASE)),
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(root),
        ))
        .id();
    let h = row_height(theme);
    let mut slots = Vec::new();
    for slot in 0..visible {
        slots.push(spawn_slot(
            commands,
            theme,
            body,
            root,
            slot,
            h,
            format!("{id}.row.{slot}"),
        ));
    }
    let note = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            Node {
                display: Display::None,
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                ..default()
            },
            inert(),
            ChildOf(body),
        ))
        .id();
    commands.entity(root).try_insert(ItemList {
        rows: Vec::new(),
        selected: None,
        chips,
        chip: 0,
        search: String::new(),
        first: 0,
        visible,
        pillar,
        noun,
        search_field,
        chip_buttons,
        shown: vec![None; slots.len()],
        slots,
        note,
        dirty: true,
    });
    root
}

fn spawn_slot(
    commands: &mut Commands,
    theme: &PrismTheme,
    body: Entity,
    list: Entity,
    slot: usize,
    h: f32,
    id: String,
) -> Slot {
    let row = commands
        .spawn((
            Node {
                height: Val::Px(h),
                width: Val::Percent(100.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(0.0)),
                border: UiRect::left(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            ItemSlot { list, slot },
            tid(id),
            ChildOf(body),
            Name::new("item row"),
        ))
        .id();
    let icon = commands
        .spawn((
            Text::new(Icon::Materials.glyph().to_string()),
            theme.icon(14.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_SECONDARY)),
            inert(),
            ChildOf(row),
        ))
        .id();
    let col = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                overflow: Overflow::clip(),
                ..default()
            },
            inert(),
            ChildOf(row),
        ))
        .id();
    let name = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::Body),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(col),
        ))
        .id();
    let path = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(col),
        ))
        .id();
    let badge = commands
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_HIGH)),
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            inert(),
            ChildOf(row),
        ))
        .id();
    let badge_text = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(badge),
        ))
        .id();
    let dot = commands
        .spawn((
            Node {
                width: Val::Px(7.0),
                height: Val::Px(7.0),
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            inert(),
            ChildOf(row),
        ))
        .id();
    Slot {
        row,
        icon,
        name,
        path,
        badge,
        badge_text,
        dot,
    }
}

// ---- observers -----------------------------------------------------------------------------------

pub(super) fn on_search(
    ev: On<SearchChanged>,
    mut lists: Query<&mut ItemList>,
    parents: Query<&ChildOf>,
) {
    for a in parents.iter_ancestors(ev.entity) {
        if let Ok(mut l) = lists.get_mut(a)
            && l.search_field == ev.entity
        {
            if l.search != ev.text {
                l.search.clone_from(&ev.text);
                l.first = 0;
                l.dirty = true;
            }
            return;
        }
    }
}

pub(super) fn on_chip(
    ev: On<ValueChange<bool>>,
    chips: Query<&ItemChipOf>,
    mut lists: Query<&mut ItemList>,
) {
    let Ok(c) = chips.get(ev.source) else { return };
    let Ok(mut l) = lists.get_mut(c.list) else {
        return;
    };
    // A chip that is already on stays on; another chip replaces it.
    let want = if ev.value { c.index } else { 0 };
    if l.chip != want {
        l.chip = want;
        l.first = 0;
    }
    l.dirty = true;
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    slots: Query<&ItemSlot>,
    lists: Query<&ItemList>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(s) = slots.get(ev.entity) else { return };
    ev.propagate(false);
    pick(s, &lists, &mut commands, ev.count >= 2);
}

fn pick(s: &ItemSlot, lists: &Query<&ItemList>, commands: &mut Commands, activate: bool) {
    if let Ok(l) = lists.get(s.list)
        && let Some(Some(index)) = l.shown.get(s.slot)
        && !l.is_header(*index)
    {
        commands.trigger(ItemPicked {
            entity: s.list,
            index: *index,
            activate,
        });
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    slots: Query<&ItemSlot>,
    lists: Query<&ItemList>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(s) = slots.get(hop) else { return };
    if ev.original_event_target() != hop || ev.input.state != ButtonState::Pressed {
        return;
    }
    match ev.input.logical_key {
        Key::Enter | Key::Space => {
            ev.propagate(false);
            pick(s, &lists, &mut commands, true);
        }
        Key::ArrowDown | Key::ArrowUp => {
            // The neighbor in the shown window is picked (the list follows the host's selection).
            let Ok(l) = lists.get(s.list) else { return };
            let to = if ev.input.logical_key == Key::ArrowDown {
                s.slot + 1
            } else {
                s.slot.wrapping_sub(1)
            };
            // A group header is stepped over.
            let to = if l
                .shown
                .get(to)
                .copied()
                .flatten()
                .is_some_and(|i| l.is_header(i))
            {
                if ev.input.logical_key == Key::ArrowDown {
                    to + 1
                } else {
                    to.wrapping_sub(1)
                }
            } else {
                to
            };
            if let Some(Some(index)) = l.shown.get(to)
                && !l.is_header(*index)
            {
                ev.propagate(false);
                commands.trigger(ItemPicked {
                    entity: s.list,
                    index: *index,
                    activate: false,
                });
            }
        }
        _ => {}
    }
}

pub(super) fn on_scroll(
    mut ev: On<PointerScroll>,
    mut lists: Query<&mut ItemList>,
    theme: Res<PrismTheme>,
) {
    let Ok(mut l) = lists.get_mut(ev.entity) else {
        return;
    };
    let n = l.filtered().len();
    if n <= l.visible {
        // Nothing to scroll: the page's scroll area takes the wheel.
        return;
    }
    ev.propagate(false);
    let lines = match ev.unit {
        MouseScrollUnit::Line => -ev.y,
        MouseScrollUnit::Pixel => -ev.y / row_height(&theme),
    };
    let first = (l.first as i64 + lines.round() as i64).clamp(0, l.max_first(n) as i64) as usize;
    if first != l.first {
        l.first = first;
        l.dirty = true;
    }
}

// ---- systems -------------------------------------------------------------------------------------

/// Fills the slots and the chips of the lists that changed.
pub(super) fn update(
    mut lists: Query<&mut ItemList>,
    mut texts: Query<&mut Text>,
    mut nodes: Query<&mut Node>,
    mut chips: Query<&mut ChipButton>,
) {
    for mut l in &mut lists {
        if !l.dirty {
            continue;
        }
        // Not through `DerefMut` again below: this is the one write per update.
        let list = l.bypass_change_detection();
        list.dirty = false;
        let filtered = list.filtered();
        let max_first = list.max_first(filtered.len());
        list.first = list.first.min(max_first);
        // The chips: their counts follow the rows (the filter text does not change them).
        for (i, chip) in list.chips.clone().iter().enumerate() {
            let n = list
                .rows
                .iter()
                .filter(|r| r.tags & HEADER == 0)
                .filter(|r| chip.tag.is_none_or(|bit| r.tags & bit != 0))
                .count();
            if let Some(e) = list.chip_buttons.get(i)
                && let Ok(mut c) = chips.get_mut(*e)
            {
                let on = i == list.chip;
                if c.on != on {
                    c.on = on;
                }
                if c.pillar != list.pillar {
                    c.pillar = list.pillar;
                }
                if let Ok(mut t) = texts.get_mut(c.label) {
                    let want = format!("{} {n}", chip.label);
                    if t.0 != want {
                        t.0 = want;
                    }
                }
            }
        }
        // The rows.
        let window: Vec<usize> = filtered
            .iter()
            .copied()
            .skip(list.first)
            .take(list.visible)
            .collect();
        list.shown = (0..list.slots.len())
            .map(|i| window.get(i).copied())
            .collect();
        // The note under the rows: nothing at all, or no match.
        let note = if list.rows.iter().all(|r| r.tags & HEADER != 0) {
            format!("No {} yet", list.noun)
        } else if filtered.is_empty() {
            let needle = list.search.trim();
            if needle.is_empty() {
                format!("No {} in this filter", list.noun)
            } else {
                format!("No match for \"{needle}\". Try a shorter word.")
            }
        } else {
            String::new()
        };
        if let Ok(mut t) = texts.get_mut(list.note)
            && t.0 != note
        {
            t.0 = note.clone();
        }
        if let Ok(mut n) = nodes.get_mut(list.note) {
            set(
                &mut n.display,
                if note.is_empty() {
                    Display::None
                } else {
                    Display::Flex
                },
            );
        }
        for (i, slot) in list.slots.iter().enumerate() {
            let item = list.shown[i].and_then(|ix| list.rows.get(ix));
            if let Ok(mut n) = nodes.get_mut(slot.row) {
                set(
                    &mut n.display,
                    if item.is_some() {
                        Display::Flex
                    } else {
                        Display::None
                    },
                );
            }
            let Some(item) = item else { continue };
            let put = |texts: &mut Query<&mut Text>, e: Entity, s: &str| {
                if let Ok(mut t) = texts.get_mut(e)
                    && t.0 != s
                {
                    t.0 = s.to_string();
                }
            };
            put(&mut texts, slot.name, &item.label);
            put(&mut texts, slot.path, &item.path);
            put(&mut texts, slot.badge_text, &item.badge);
            put(&mut texts, slot.icon, &item.icon.glyph().to_string());
            if let Ok(mut n) = nodes.get_mut(slot.badge) {
                set(
                    &mut n.display,
                    if item.badge.is_empty() {
                        Display::None
                    } else {
                        Display::Flex
                    },
                );
            }
        }
        // Wake the style system (it reads `ItemList` by change).
        l.set_changed();
    }
}

type SlotQuery<'a> = (
    &'a ItemSlot,
    &'a Hovered,
    &'a mut BackgroundColor,
    &'a mut BorderColor,
);

/// The look of the rows: selected, hovered, dirty dot, icon tint.
pub(super) fn style(
    theme: Res<PrismTheme>,
    lists: Query<&ItemList>,
    mut rows: Query<SlotQuery>,
    mut colors: Query<&mut TextColor>,
    mut dots: Query<&mut BackgroundColor, Without<ItemSlot>>,
) {
    for (s, hovered, mut bg, mut border) in &mut rows {
        let Ok(l) = lists.get(s.list) else { continue };
        let Some(slot) = l.slots.get(s.slot) else {
            continue;
        };
        let item = l.shown.get(s.slot).copied().flatten();
        let selected = item.is_some() && item == l.selected;
        let header = item.is_some_and(|i| l.is_header(i));
        let fill = if selected {
            theme.tinted(token::SURFACE_BASE, l.pillar.accent(), 0.10)
        } else if hovered.get() && !header {
            theme.color(token::SURFACE_HIGH)
        } else {
            Color::NONE
        };
        set(&mut bg.0, fill);
        set(
            &mut *border,
            BorderColor::all(if selected {
                theme.color(l.pillar.accent())
            } else {
                Color::NONE
            }),
        );
        if let Ok(mut c) = colors.get_mut(slot.name) {
            set(
                &mut c.0,
                theme.color(if header {
                    token::TEXT_SECONDARY
                } else {
                    token::TEXT_PRIMARY
                }),
            );
        }
        if let Ok(mut c) = colors.get_mut(slot.icon) {
            set(
                &mut c.0,
                theme.color(if selected {
                    l.pillar.accent()
                } else {
                    token::TEXT_SECONDARY
                }),
            );
        }
        let dirty = item.and_then(|i| l.rows.get(i)).is_some_and(|r| r.dirty);
        if let Ok(mut d) = dots.get_mut(slot.dot) {
            set(
                &mut d.0,
                if dirty {
                    theme.color(l.pillar.accent())
                } else {
                    Color::NONE
                },
            );
        }
    }
}
