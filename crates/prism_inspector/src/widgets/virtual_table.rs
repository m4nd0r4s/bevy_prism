//! `virtual_table` (and `virtual_list`, a single-column table): fixed row height and **only the
//! visible rows spawned** (Feathers' `listview` instantiates all of them, B13). Navigates 1M
//! rows: scrolling only changes the index of the first row and the cell text.
//!
//! The owner fills the cells: it reads [`VirtualTable::first`]/[`VirtualTable::visible`] (or observes
//! [`TableScrolled`]) and writes [`VirtualTableData`] with the rows of the visible window.

use bevy::feathers::tokens;
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::events::PointerScroll;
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
    let table = commands
        .spawn((
            VirtualTable {
                rows,
                first: 0,
                visible,
                columns: columns.iter().map(|s| s.to_string()).collect(),
                widths: widths.to_vec(),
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
                .spawn((cell_node(widths, c, ncol), ChildOf(header)))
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
                    ..row(0.0)
                },
                ChildOf(table),
            ))
            .observe(on_row_activate)
            .id();
        if slot % 2 == 1 {
            commands.entity(r).insert(bg(tokens::GROUP_BG));
        }
        for column in 0..ncol {
            commands
                .spawn((cell_node(widths, column, ncol), ChildOf(r)))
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

fn cell_node(widths: &[f32], c: usize, n: usize) -> Node {
    let w = widths.get(c).copied().unwrap_or(80.0);
    Node {
        width: if c + 1 == n { Val::Auto } else { Val::Px(w) },
        flex_grow: if c + 1 == n { 1.0 } else { 0.0 },
        // Fixed columns do not shrink when the last one has long text.
        flex_shrink: if c + 1 == n { 1.0 } else { 0.0 },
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
