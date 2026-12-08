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
use bevy::ui::OverflowAxis;
use bevy::ui_widgets::{Activate, Button};

use super::kit::Ellipsis;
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
    /// Width of each column (px); the last one stretches (a fit table only grows them).
    pub widths: Vec<f32>,
    /// Columns whose text is aligned to the right (numbers); the missing ones are left aligned.
    pub right: Vec<bool>,
    /// The selected row (an absolute index): its slot is tinted while it is in the window.
    pub selected: Option<u64>,
    /// Columns **fit their content** (prism-az1.112): a column is as wide as its widest cell or
    /// title (never narrower than `widths` says, never wider than [`MAX_COLUMN_W`]), a cell
    /// that still does not fit ends with `…`, and a table wider than its box scrolls
    /// horizontally (wheel or trackpad sideways, `Shift` + wheel, or the bar under the rows).
    pub fit: bool,
    /// Horizontal offset of the rows, logical px (fit tables).
    pub scroll_x: f32,
}

/// The widest a fitted column grows (logical px).
pub const MAX_COLUMN_W: f32 = 360.0;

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

/// The header or a row of a fit table: it is as wide as the columns and slides with the
/// horizontal scroll.
#[derive(Component, Clone, Copy, Debug)]
pub struct TableLine {
    /// The table.
    pub table: Entity,
}

/// The box of a column's cell (in the header or a row): its width follows the table's `widths`.
#[derive(Component, Clone, Copy, Debug)]
pub struct TableColumnBox {
    /// The table.
    pub table: Entity,
    /// Column.
    pub column: usize,
}

/// The title text of a column of a fit table (measured with the cells).
#[derive(Component, Clone, Copy, Debug)]
pub struct TableTitle {
    /// The table.
    pub table: Entity,
    /// Column.
    pub column: usize,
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
    spawn_table(
        commands, fonts, parent, columns, widths, right, rows, visible, false,
    )
}

/// A table whose columns **fit their content** and that scrolls sideways when they do not fit
/// the box ([`VirtualTable::fit`]). `widths` are the starting widths (a column only grows).
#[allow(clippy::too_many_arguments)]
pub fn spawn_virtual_table_fit(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    columns: &[&str],
    widths: &[f32],
    right: &[bool],
    rows: u64,
    visible: usize,
) -> Entity {
    let table = spawn_table(
        commands, fonts, parent, columns, widths, right, rows, visible, true,
    );
    spawn_hscrollbar(commands, table);
    table
}

#[allow(clippy::too_many_arguments)]
fn spawn_table(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    columns: &[&str],
    widths: &[f32],
    right: &[bool],
    rows: u64,
    visible: usize,
    fit: bool,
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
                fit,
                scroll_x: 0.0,
            },
            VirtualTableData::default(),
            Node {
                width: Val::Percent(100.0),
                // Fixed height (rows): the panel's scroll area scrolls instead of squeezing it.
                flex_shrink: 0.0,
                // A fit table is a scroll area on x (its rows slide with `scroll_x`), so the rows
                // that are scrolled out are hidden on purpose, not clipped by accident.
                overflow: if fit {
                    Overflow {
                        x: OverflowAxis::Scroll,
                        y: OverflowAxis::Clip,
                    }
                } else {
                    Overflow::clip()
                },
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
        if fit {
            commands.entity(header).insert((
                TableLine { table },
                Node {
                    height: Val::Px(row_h),
                    flex_shrink: 0.0,
                    ..row(0.0)
                },
            ));
        }
        for (c, title) in columns.iter().enumerate() {
            let cell = commands
                .spawn((cell_node(widths, right, c, ncol, fit), ChildOf(header)))
                .id();
            if fit {
                commands
                    .entity(cell)
                    .insert(TableColumnBox { table, column: c });
            }
            let mut t = commands.spawn((text(fonts, *title, TextStyle::MonoDim), ChildOf(cell)));
            if fit {
                t.insert((
                    TableTitle { table, column: c },
                    Node {
                        min_width: Val::Px(0.0),
                        margin: if right.get(c).copied().unwrap_or(false) {
                            UiRect::left(Val::Auto)
                        } else {
                            UiRect::ZERO
                        },
                        ..default()
                    },
                ));
            }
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
        if fit {
            commands.entity(r).insert((
                TableLine { table },
                Node {
                    height: Val::Px(row_h),
                    border: UiRect::left(Val::Px(2.0)),
                    flex_shrink: 0.0,
                    ..row(0.0)
                },
            ));
        }
        for column in 0..ncol {
            let cell = commands
                .spawn((cell_node(widths, right, column, ncol, fit), ChildOf(r)))
                .id();
            if fit {
                commands
                    .entity(cell)
                    .insert(TableColumnBox { table, column });
            }
            let mut t = commands.spawn((
                TableCell {
                    table,
                    slot,
                    column,
                },
                text(fonts, "", TextStyle::Mono),
                ChildOf(cell),
            ));
            if fit {
                // The cell limits the text (`Ellipsis::within`); a number sits at the cell's right
                // edge with an auto margin.
                t.insert((
                    Ellipsis::new("").within(cell),
                    Node {
                        min_width: Val::Px(0.0),
                        margin: if right.get(column).copied().unwrap_or(false) {
                            UiRect::left(Val::Auto)
                        } else {
                            UiRect::ZERO
                        },
                        ..default()
                    },
                ));
            }
        }
    }
    table
}

fn cell_node(widths: &[f32], right: &[bool], c: usize, n: usize, fit: bool) -> Node {
    let w = widths.get(c).copied().unwrap_or(80.0);
    if fit {
        return Node {
            justify_content: if right.get(c).copied().unwrap_or(false) {
                JustifyContent::FlexEnd
            } else {
                JustifyContent::FlexStart
            },
            width: Val::Px(w),
            flex_shrink: 0.0,
            min_width: Val::Px(0.0),
            padding: UiRect::horizontal(Val::Px(4.0)),
            overflow: Overflow::clip(),
            ..default()
        };
    }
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
    // A fit table slides sideways when the gesture is mostly horizontal.
    if t.fit && ev.x.abs() > ev.y.abs() {
        let px = match ev.unit {
            MouseScrollUnit::Line => ev.x * 40.0,
            MouseScrollUnit::Pixel => ev.x,
        };
        t.scroll_x = (t.scroll_x - px).max(0.0);
        return;
    }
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
    mut cells: Query<(&TableCell, &mut Text, Option<&mut Ellipsis>)>,
) {
    for (table, t, data) in &tables {
        let off = t.first.saturating_sub(data.first) as usize;
        for (cell, mut txt, ellipsis) in cells.iter_mut().filter(|(c, _, _)| c.table == table) {
            let v = data
                .cells
                .get(off + cell.slot)
                .and_then(|r| r.get(cell.column))
                .map(String::as_str)
                .unwrap_or("");
            // A fit table's cell shortens itself with `…`: the `Ellipsis` writes the text.
            if let Some(mut e) = ellipsis {
                if e.full != v {
                    e.set(v);
                }
            } else if txt.0 != v {
                txt.0 = v.to_string();
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Fit tables: columns that fit their content, and the sideways scroll (prism-az1.112)
// ---------------------------------------------------------------------------------------------

/// The horizontal scrollbar of a fit table: a track along the bottom edge, shown only while the
/// columns are wider than the table.
#[derive(Component, Clone, Copy, Debug)]
pub struct HScrollbar {
    /// The table it scrolls.
    pub table: Entity,
    drag_from: Option<f32>,
}

/// The thumb of an [`HScrollbar`].
#[derive(Component, Clone, Copy, Debug)]
pub struct HScrollbarThumb;

/// Height of the horizontal scrollbar (logical px).
pub const HSCROLLBAR_H: f32 = 6.0;

fn spawn_hscrollbar(commands: &mut Commands, table: Entity) {
    let track = commands
        .spawn((
            HScrollbar {
                table,
                drag_from: None,
            },
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                bottom: Val::Px(0.0),
                height: Val::Px(HSCROLLBAR_H),
                display: Display::None,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            bg(tokens::SCROLLBAR_BG),
            ChildOf(table),
            Name::new("prism_inspector: table horizontal scrollbar"),
        ))
        .observe(on_hbar_drag_start)
        .observe(on_hbar_drag)
        .id();
    commands.spawn((
        HScrollbarThumb,
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            left: Val::Px(0.0),
            width: Val::Px(20.0),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            ..default()
        },
        bg(tokens::SCROLLBAR_THUMB),
        Pickable::IGNORE,
        ChildOf(track),
    ));
}

fn on_hbar_drag_start(
    ev: On<PointerDragStart>,
    mut bars: Query<&mut HScrollbar>,
    tables: Query<&VirtualTable>,
) {
    let Ok(mut bar) = bars.get_mut(ev.event_target()) else {
        return;
    };
    bar.drag_from = tables.get(bar.table).ok().map(|t| t.scroll_x);
}

fn on_hbar_drag(
    ev: On<PointerDrag>,
    bars: Query<(&HScrollbar, &ComputedNode)>,
    mut tables: Query<(&mut VirtualTable, &ComputedNode)>,
) {
    let Ok((bar, track)) = bars.get(ev.event_target()) else {
        return;
    };
    let (Some(from), Ok((mut t, node))) = (bar.drag_from, tables.get_mut(bar.table)) else {
        return;
    };
    let track_w = (track.size().x * track.inverse_scale_factor).max(1.0);
    let total = total_width(&t);
    let px_per_px = total / track_w.max(1.0);
    t.scroll_x = (from + ev.distance.x * px_per_px).max(0.0);
}

/// The width of all the columns of a table, with the row's selection edge.
pub fn total_width(t: &VirtualTable) -> f32 {
    t.widths.iter().sum::<f32>() + 2.0
}

/// Grows each column of a fit table to the widest of its cells and its title (never shrinks: the
/// columns would jump while the rows scroll). A cell that is shortened by its `Ellipsis` counts
/// with its whole width, up to [`MAX_COLUMN_W`].
pub(crate) fn fit_columns(
    tables: Query<(Entity, &VirtualTable)>,
    cells: Query<(&TableCell, &ComputedNode, Option<&Ellipsis>)>,
    titles: Query<(&TableTitle, &ComputedNode)>,
    mut grow: Local<bevy::platform::collections::HashMap<(Entity, usize), f32>>,
    mut writer: Commands,
) {
    if !tables.iter().any(|(_, t)| t.fit) {
        return;
    }
    grow.clear();
    let mut note = |table: Entity, column: usize, w: f32| {
        let e = grow.entry((table, column)).or_insert(0.0);
        *e = e.max(w);
    };
    for (c, node, e) in &cells {
        let content = node.content_size().x * node.inverse_scale_factor;
        let w = e.and_then(Ellipsis::full_width).unwrap_or(content);
        note(c.table, c.column, w + 9.0);
    }
    for (c, node) in &titles {
        note(
            c.table,
            c.column,
            node.content_size().x * node.inverse_scale_factor + 9.0,
        );
    }
    let mut changes: Vec<(Entity, usize, f32)> = Vec::new();
    for (&(table, column), &need) in grow.iter() {
        let Ok((_, t)) = tables.get(table) else {
            continue;
        };
        let have = t.widths.get(column).copied().unwrap_or(0.0);
        let want = need.ceil().min(MAX_COLUMN_W);
        if t.fit && want > have + 0.5 {
            changes.push((table, column, want));
        }
    }
    if changes.is_empty() {
        return;
    }
    writer.queue(move |world: &mut World| {
        for (table, column, w) in changes {
            if let Some(mut t) = world.get_mut::<VirtualTable>(table) {
                if t.widths.len() <= column {
                    t.widths.resize(column + 1, 80.0);
                }
                if t.widths[column] < w {
                    t.widths[column] = w;
                }
            }
        }
    });
}

/// Applies a fit table's widths and scroll to its boxes, and places the horizontal scrollbar.
pub(crate) fn apply_fit(
    mut tables: Query<(Entity, &mut VirtualTable, &ComputedNode)>,
    mut boxes: Query<(&TableColumnBox, &mut Node), Without<TableLine>>,
    mut lines: Query<(&TableLine, &mut Node), Without<TableColumnBox>>,
    bars: Query<(Entity, &HScrollbar, &Children)>,
    mut nodes: Query<&mut Node, (Without<TableColumnBox>, Without<TableLine>)>,
) {
    for (table, mut t, computed) in &mut tables {
        if !t.fit {
            continue;
        }
        let view = (computed.size().x * computed.inverse_scale_factor).max(1.0);
        let total = total_width(&t);
        let max = (total - view).max(0.0);
        let x = t.scroll_x.clamp(0.0, max);
        if (x - t.scroll_x).abs() > 0.01 {
            t.scroll_x = x;
        }
        // The columns' widths, only where they differ.
        for (b, mut n) in &mut boxes {
            if b.table != table {
                continue;
            }
            let want = Val::Px(t.widths.get(b.column).copied().unwrap_or(80.0));
            if n.width != want {
                n.width = want;
            }
        }
        for (l, mut n) in &mut lines {
            if l.table != table {
                continue;
            }
            let (w, left) = (Val::Px(total), Val::Px(-x));
            if n.width != w {
                n.width = w;
            }
            if n.left != left {
                n.left = left;
            }
        }
        for (track, bar, kids) in &bars {
            if bar.table != table {
                continue;
            }
            let needed = max > 0.5;
            if let Ok(mut n) = nodes.get_mut(track) {
                let want = if needed { Display::Flex } else { Display::None };
                if n.display != want {
                    n.display = want;
                }
            }
            if needed {
                let share = (view / total).clamp(0.0, 1.0);
                let thumb = (view * share).max(24.0).min(view);
                let at = (view - thumb) * (x / max);
                for k in kids.iter() {
                    if let Ok(mut n) = nodes.get_mut(k) {
                        let (w, l) = (Val::Px(thumb), Val::Px(at));
                        if n.width != w {
                            n.width = w;
                        }
                        if n.left != l {
                            n.left = l;
                        }
                    }
                }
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
