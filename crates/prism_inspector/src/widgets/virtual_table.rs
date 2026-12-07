//! `virtual_table` (and `virtual_list`, a single-column table): fixed row height and **only the
//! visible rows spawned** (Feathers' `listview` instantiates all of them, B13). Navigates 1M
//! rows: scrolling only changes the index of the first row and the cell text.
//!
//! The owner fills the cells: it reads [`VirtualTable::first`]/[`VirtualTable::visible`] (or observes
//! [`TableScrolled`]) and writes [`VirtualTableData`] with the rows of the visible window.

use bevy::feathers::tokens;
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::events::{PointerDrag, PointerDragStart, PointerPress, PointerScroll};
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use super::style::{InspectorFonts, TextStyle, bg, column, row, row_height, text};

/// The table.
#[derive(Component, Clone, Debug)]
pub struct VirtualTable {
    /// Total rows.
    pub rows: u64,
    /// Index of the first visible row.
    pub first: u64,
    /// Spawned rows (the visible ones).
    pub visible: usize,
    /// Column titles (empty: no header).
    pub columns: Vec<String>,
    /// Width of each column (px); the last one stretches.
    pub widths: Vec<f32>,
    /// Columns whose text is aligned to the right (numbers); the missing ones are left aligned.
    pub right: Vec<bool>,
    /// The selected row (an absolute index): its slot is tinted while it is in the window.
    pub selected: Option<u64>,
}

impl VirtualTable {
    /// The range of visible rows.
    pub fn window(&self) -> std::ops::Range<u64> {
        self.first..(self.first + self.visible as u64).min(self.rows)
    }

    /// Largest possible `first`.
    pub fn max_first(&self) -> u64 {
        self.rows.saturating_sub(self.visible as u64)
    }
}

/// The cell texts of the visible window (row × column), written by the owner.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct VirtualTableData {
    /// Index of the first row that `cells` corresponds to.
    pub first: u64,
    /// Cells.
    pub cells: Vec<Vec<String>>,
}

/// A spawned row (the `slot`-th visible row).
#[derive(Component, Clone, Copy, Debug)]
pub struct TableRow {
    /// The table.
    pub table: Entity,
    /// Position in the window.
    pub slot: usize,
}

/// A cell.
#[derive(Component, Clone, Copy, Debug)]
pub struct TableCell {
    /// The table.
    pub table: Entity,
    /// Position in the window.
    pub slot: usize,
    /// Column.
    pub column: usize,
}

/// Triggered on the table when the visible window changes.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct TableScrolled {
    /// The table.
    pub entity: Entity,
    /// First visible row.
    pub first: u64,
}

/// Triggered on the table when a row is activated (click).
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct RowActivated {
    /// The table.
    pub entity: Entity,
    /// Row index (absolute, not the position in the window).
    pub row: u64,
}

fn on_row_activate(
    ev: On<Activate>,
    rows: Query<&TableRow>,
    tables: Query<&VirtualTable>,
    mut commands: Commands,
) {
    let Ok(r) = rows.get(ev.entity) else { return };
    let Ok(t) = tables.get(r.table) else { return };
    let row = t.first + r.slot as u64;
    if row < t.rows {
        commands.trigger(RowActivated {
            entity: r.table,
            row,
        });
    }
}

/// Spawns a table of `rows` rows, `visible` of them visible, as a child of `parent`.
pub fn spawn_virtual_table(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    columns: &[&str],
    widths: &[f32],
    rows: u64,
    visible: usize,
) -> Entity {
    spawn_virtual_table_aligned(commands, fonts, parent, columns, widths, &[], rows, visible)
}

/// [`spawn_virtual_table`] with the columns in `right` aligned to the right (numbers).
#[allow(clippy::too_many_arguments)]
pub fn spawn_virtual_table_aligned(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    columns: &[&str],
    widths: &[f32],
    right: &[bool],
    rows: u64,
    visible: usize,
) -> Entity {
    let table = commands
        .spawn((
            VirtualTable {
                rows,
                first: 0,
                visible,
                columns: columns.iter().map(|s| s.to_string()).collect(),
                widths: widths.to_vec(),
                right: right.to_vec(),
                selected: None,
            },
            VirtualTableData::default(),
            Node {
                width: Val::Percent(100.0),
                // Fixed height (rows): the panel's scroll area scrolls instead of squeezing it.
                flex_shrink: 0.0,
                overflow: Overflow::clip(),
                ..column(0.0)
            },
            bg(tokens::SUBPANE_BODY_BG),
            ChildOf(parent),
            Name::new("prism_inspector: virtual table"),
        ))
        .observe(on_scroll)
        .id();
    let ncol = columns.len().max(1);
    let row_h = row_height(fonts);
    if !columns.is_empty() {
        let header = commands
            .spawn((
                Node {
                    height: Val::Px(row_h),
                    ..row(0.0)
                },
                bg(tokens::SUBPANE_HEADER_BG),
                ChildOf(table),
            ))
            .id();
        for (c, title) in columns.iter().enumerate() {
            commands
                .spawn((cell_node(widths, right, c, ncol), ChildOf(header)))
                .with_child(text(fonts, *title, TextStyle::MonoDim));
        }
    }
    for slot in 0..visible {
        let r = commands
            .spawn((
                TableRow { table, slot },
                Button,
                Node {
                    height: Val::Px(row_h),
                    border: UiRect::left(Val::Px(2.0)),
                    ..row(0.0)
                },
                BorderColor::all(Color::NONE),
                ChildOf(table),
            ))
            .observe(on_row_activate)
            .id();
        if slot % 2 == 1 {
            commands.entity(r).insert(bg(tokens::GROUP_BG));
        }
        for column in 0..ncol {
            commands
                .spawn((cell_node(widths, right, column, ncol), ChildOf(r)))
                .with_child((
                    TableCell {
                        table,
                        slot,
                        column,
                    },
                    text(fonts, "", TextStyle::Mono),
                ));
        }
    }
    table
}

fn cell_node(widths: &[f32], right: &[bool], c: usize, n: usize) -> Node {
    let w = widths.get(c).copied().unwrap_or(80.0);
    // The last column takes what is left, unless numbers are aligned to the right: a number
    // that far from its neighbors is not read with them.
    let stretch = c + 1 == n && !right.iter().any(|&r| r);
    Node {
        justify_content: if right.get(c).copied().unwrap_or(false) {
            JustifyContent::FlexEnd
        } else {
            JustifyContent::FlexStart
        },
        width: if stretch { Val::Auto } else { Val::Px(w) },
        flex_grow: if stretch { 1.0 } else { 0.0 },
        // Fixed columns do not shrink when the last one has long text.
        flex_shrink: if stretch { 1.0 } else { 0.0 },
        min_width: Val::Px(0.0),
        padding: UiRect::horizontal(Val::Px(4.0)),
        overflow: Overflow::clip(),
        ..default()
    }
}

/// Scrolls the table so that `first` is the first row (clamped to the valid range).
pub fn scroll_to(world: &mut World, table: Entity, first: u64) {
    let Some(mut t) = world.get_mut::<VirtualTable>(table) else {
        return;
    };
    let first = first.min(t.max_first());
    if t.first != first {
        t.first = first;
        world.trigger(TableScrolled {
            entity: table,
            first,
        });
    }
}

fn on_scroll(
    mut ev: On<PointerScroll>,
    mut tables: Query<&mut VirtualTable>,
    theme: Res<InspectorFonts>,
    mut commands: Commands,
) {
    let Ok(mut t) = tables.get_mut(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let lines = match ev.unit {
        MouseScrollUnit::Line => -ev.y * 3.0,
        MouseScrollUnit::Pixel => -ev.y / row_height(&theme),
    };
    // Fast scrolling in huge tables: accelerates with the size.
    let speed = if t.rows > 100_000 { 50.0 } else { 1.0 };
    let delta = (lines * speed).round() as i64;
    let first = (t.first as i64 + delta).clamp(0, t.max_first() as i64) as u64;
    if first != t.first {
        t.first = first;
        commands.trigger(TableScrolled {
            entity: ev.entity,
            first,
        });
    }
}

/// Copies the texts from [`VirtualTableData`] to the cells (only those that changed).
pub(crate) fn fill_cells(
    tables: Query<(Entity, &VirtualTable, &VirtualTableData), Changed<VirtualTableData>>,
    mut cells: Query<(&TableCell, &mut Text)>,
) {
    for (table, t, data) in &tables {
        let off = t.first.saturating_sub(data.first) as usize;
        for (cell, mut txt) in cells.iter_mut().filter(|(c, _)| c.table == table) {
            let v = data
                .cells
                .get(off + cell.slot)
                .and_then(|r| r.get(cell.column))
                .map(String::as_str)
                .unwrap_or("");
            if txt.0 != v {
                txt.0 = v.to_string();
            }
        }
    }
}

/// Marks the slot that shows the selected row ([`VirtualTable::selected`]) with an accent edge.
pub(crate) fn style_selected(
    theme: Option<Res<crate::theme::PrismTheme>>,
    tables: Query<&VirtualTable>,
    mut rows: Query<(&TableRow, &mut BorderColor)>,
) {
    let Some(theme) = theme else { return };
    let accent = BorderColor::all(theme.color(crate::theme::token::ACCENT_COMPUTE));
    for (r, mut border) in &mut rows {
        let Ok(t) = tables.get(r.table) else { continue };
        let want = if t.selected == Some(t.first + r.slot as u64) {
            accent
        } else {
            BorderColor::all(Color::NONE)
        };
        if *border != want {
            *border = want;
        }
    }
}

/// `virtual_list`: a single-column table, without a header.
pub fn spawn_virtual_list(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    rows: u64,
    visible: usize,
) -> Entity {
    spawn_virtual_table(commands, fonts, parent, &[], &[], rows, visible)
}

// ---------------------------------------------------------------------------------------------
// The scrollbar (prism-az1.80)
// ---------------------------------------------------------------------------------------------

/// A scrollbar on a [`VirtualTable`]: a track along the table's right edge with a thumb whose
/// size and place follow `first` and `rows` (so a wheel or trackpad scroll moves it), and which
/// scrolls the table when it is pressed or dragged. It shows only while there are more rows than
/// the table shows.
#[derive(Component, Clone, Copy, Debug)]
pub struct VirtualScrollbar {
    /// The table it scrolls.
    pub table: Entity,
    /// The first row when a drag began.
    drag_from: Option<u64>,
}

/// The thumb of a [`VirtualScrollbar`] (a child of the track).
#[derive(Component, Clone, Copy, Debug)]
pub struct VirtualScrollbarThumb;

/// Width of the scrollbar's track (logical px).
pub const SCROLLBAR_W: f32 = 6.0;

/// Spawns a scrollbar for `table` (the header row's height is skipped when the table has one).
/// Returns the track.
pub fn spawn_virtual_scrollbar(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    table: Entity,
    has_header: bool,
) -> Entity {
    let top = if has_header { row_height(fonts) } else { 0.0 };
    let track = commands
        .spawn((
            VirtualScrollbar {
                table,
                drag_from: None,
            },
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(1.0),
                top: Val::Px(top),
                bottom: Val::Px(0.0),
                width: Val::Px(SCROLLBAR_W),
                display: Display::None,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            bg(tokens::SCROLLBAR_BG),
            ChildOf(table),
            Name::new("prism_inspector: virtual scrollbar"),
        ))
        .observe(on_bar_press)
        .observe(on_bar_drag_start)
        .observe(on_bar_drag)
        .id();
    commands.spawn((
        VirtualScrollbarThumb,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            top: Val::Px(0.0),
            height: Val::Px(20.0),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            ..default()
        },
        bg(tokens::SCROLLBAR_THUMB),
        Pickable::IGNORE,
        ChildOf(track),
    ));
    track
}

fn track_height(node: &ComputedNode) -> f32 {
    (node.size().y * node.inverse_scale_factor).max(1.0)
}

/// Scrolls `table` to `first` and tells whoever listens.
fn set_first(
    table: Entity,
    first: u64,
    tables: &mut Query<&mut VirtualTable>,
    commands: &mut Commands,
) {
    let Ok(mut t) = tables.get_mut(table) else {
        return;
    };
    let first = first.min(t.max_first());
    if first != t.first {
        t.first = first;
        commands.trigger(TableScrolled {
            entity: table,
            first,
        });
    }
}

/// A press on the track centers the thumb on the pointer (the track's own `hit.position` is
/// normalized to its box, origin at the center).
fn on_bar_press(
    ev: On<PointerPress>,
    bars: Query<&VirtualScrollbar>,
    mut tables: Query<&mut VirtualTable>,
    mut commands: Commands,
) {
    let Ok(bar) = bars.get(ev.event_target()) else {
        return;
    };
    let Some(pos) = ev.hit.position else { return };
    let Ok(t) = tables.get(bar.table) else { return };
    let frac = (pos.y + 0.5).clamp(0.0, 1.0);
    let visible_frac = t.visible as f32 / t.rows.max(1) as f32;
    let first = (((frac - visible_frac * 0.5) * t.rows as f32).max(0.0)).round() as u64;
    set_first(bar.table, first, &mut tables, &mut commands);
}

fn on_bar_drag_start(
    ev: On<PointerDragStart>,
    mut bars: Query<&mut VirtualScrollbar>,
    tables: Query<&VirtualTable>,
) {
    let Ok(mut bar) = bars.get_mut(ev.event_target()) else {
        return;
    };
    bar.drag_from = tables.get(bar.table).ok().map(|t| t.first);
}

fn on_bar_drag(
    ev: On<PointerDrag>,
    bars: Query<(&VirtualScrollbar, &ComputedNode)>,
    mut tables: Query<&mut VirtualTable>,
    mut commands: Commands,
) {
    let Ok((bar, node)) = bars.get(ev.event_target()) else {
        return;
    };
    let (Some(from), Ok(t)) = (bar.drag_from, tables.get(bar.table)) else {
        return;
    };
    // Logical px of the pointer's travel, over the track's height, is the fraction of the rows.
    let rows_per_px = t.rows as f32 / track_height(node);
    let first = (from as f32 + ev.distance.y * rows_per_px).round().max(0.0) as u64;
    set_first(bar.table, first, &mut tables, &mut commands);
}

/// Places every thumb (and shows or hides the track): the size is the share of the rows that
/// are visible, the place is `first` over the rows. Runs only when a table or a track changed
/// (a track whose table did not move costs a comparison).
pub(crate) fn sync_scrollbars(
    bars: Query<(Entity, &VirtualScrollbar, &ComputedNode, &Children)>,
    tables: Query<&VirtualTable>,
    mut nodes: Query<&mut Node>,
    mut seen: Local<bevy::platform::collections::HashMap<Entity, (u64, u64, usize, u32)>>,
) {
    for (track, bar, computed, kids) in &bars {
        let Ok(t) = tables.get(bar.table) else {
            continue;
        };
        let h = track_height(computed);
        let key = (t.rows, t.first, t.visible, h.round() as u32);
        if seen.get(&track) == Some(&key) {
            continue;
        }
        seen.insert(track, key);
        let needed = t.rows > t.visible as u64;
        if let Ok(mut n) = nodes.get_mut(track) {
            let want = if needed { Display::Flex } else { Display::None };
            if n.display != want {
                n.display = want;
            }
        }
        if !needed {
            continue;
        }
        let share = (t.visible as f32 / t.rows as f32).clamp(0.0, 1.0);
        let thumb_h = (h * share).max(16.0).min(h);
        let range = (h - thumb_h).max(0.0);
        let at = if t.max_first() == 0 {
            0.0
        } else {
            range * (t.first as f32 / t.max_first() as f32)
        };
        for k in kids.iter() {
            if let Ok(mut n) = nodes.get_mut(k) {
                n.top = Val::Px(at);
                n.height = Val::Px(thumb_h);
            }
        }
    }
}
