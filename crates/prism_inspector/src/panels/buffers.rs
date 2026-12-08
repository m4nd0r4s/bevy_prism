//! Buffers page (`docs/ux-overhaul-proposal.md` §5.4): the storage `ShaderBuffer`s and, for the
//! selected one, its elements in a virtual table (only the visible rows are read from the GPU, with
//! `InspectorCommand::ReadBuffer`; the read only exists while the page is visible, prism-0cz.29).
//!
//! - **The list** is the kit's [`ItemList`]: chips (typed, raw, in use), the element and the size
//!   on the second line, pinned buffers first.
//! - **The table**: columns named and typed after the `GpuType`'s WGSL declaration, numbers aligned
//!   to the right, the index column first, a **row selection** (`Cmd+C` copies the row as a line of
//!   tab-separated values), **go to row** and the virtual scrollbar (a million rows cost nothing).
//! - **A format** for a buffer with no reflection: `f32x3, u32, f32` decodes the raw bytes, remembered
//!   per buffer ([`prism_inspector_core::buffer_table::parse_format`]).
//! - **Export**: the rows in view as CSV or JSON, copied or written under `.prism/exports/`
//!   ([`prism_inspector_core::buffer_table`]).
//! - **The histogram** of any `f32` column, with its range on the y axis.
//! - A buffer that cannot be read says so and how to fix it (`BufferUsages::COPY_SRC`).

use std::collections::{BTreeSet, HashMap};

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_bevy_compat::render::ShaderBuffer;
use prism_inspector_core::buffer_table::{self, go_to, parse_format, window_for};
use prism_inspector_core::{BufferEntry, FieldLayout, InspectorCommand, InspectorModel};

use super::{InspectorUi, InspectorUiCommand, Panel, clear};
use crate::fonts::Icon;
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::tid;
use crate::widgets::kit::{
    ButtonKind, ChipTone, ItemChip, ItemList, ItemRow, KitClipboard, NumberSpec, SearchChanged,
    ShowToast, spawn_button, spawn_chip, spawn_number_field, spawn_search_field,
};
use crate::widgets::plot::{Plot, PlotMode, spawn_plot};
use crate::widgets::style::{column, row};
use crate::widgets::virtual_table::{
    RowActivated, TableScrolled, scroll_to, spawn_virtual_scrollbar, spawn_virtual_table_aligned,
};
use crate::widgets::{VirtualTable, VirtualTableData};

const PILLAR: Pillar = Pillar::Compute;

/// Visible rows of a buffer table.
pub const BUFFER_ROWS: usize = 16;

/// The table of the selected buffer.
#[derive(Component)]
pub struct BufferTable(pub AssetId<ShaderBuffer>);

/// The NaN/read-state text.
#[derive(Component)]
pub struct BufferInfoText;

/// The chart of an `f32` column.
#[derive(Component)]
pub struct BufferPlot;

/// The label of the histogram's y axis.
#[derive(Component)]
pub struct PlotAxisText;

/// The format field of a raw buffer (by the buffer's name).
#[derive(Component)]
pub struct FormatField(pub String);

/// The text of a format field changed: a good format is kept for the buffer, a bad one says why.
pub(crate) fn on_format(
    ev: On<SearchChanged>,
    fields: Query<&FormatField>,
    parents: Query<&ChildOf>,
    mut panel: ResMut<BuffersPanel>,
) {
    let Some(name) = std::iter::once(ev.entity)
        .chain(parents.iter_ancestors(ev.entity))
        .find_map(|e| fields.get(e).ok())
        .map(|f| f.0.clone())
    else {
        return;
    };
    let text = ev.text.trim().to_string();
    if text.is_empty() {
        panel.formats.remove(&name);
        panel.format_error = None;
    } else {
        match parse_format(&text) {
            Ok(_) => {
                panel.formats.insert(name, text);
                panel.format_error = None;
            }
            Err(e) => panel.format_error = Some(e),
        }
    }
}

/// The format field's error line.
#[derive(Component)]
pub struct FormatError;

const TAG_TYPED: u32 = 1 << 1;
const TAG_RAW: u32 = 1 << 2;
const TAG_USED: u32 = 1 << 3;

/// The chips of the buffer list.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "typed",
            label: "Typed",
            tag: Some(TAG_TYPED),
        },
        ItemChip {
            id: "raw",
            label: "Raw",
            tag: Some(TAG_RAW),
        },
        ItemChip {
            id: "used",
            label: "In use",
            tag: Some(TAG_USED),
        },
    ]
}

fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MiB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KiB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

/// How a buffer's bytes become rows: the fields, the bytes per row, and the unit the model reads in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The columns.
    pub fields: Vec<FieldLayout>,
    /// Bytes per row.
    pub stride: u64,
    /// Bytes per element the model reads (`ReadBuffer` counts rows in these).
    pub unit: u64,
    /// The buffer has no reflection: the format string decodes it.
    pub raw: bool,
}

/// The layout the page reads `b` with, given the format the user typed for it (raw buffers only).
pub fn layout_of(b: &BufferEntry, format: Option<&(Vec<FieldLayout>, u64)>) -> Layout {
    match &b.element {
        Some(e) => Layout {
            fields: b.fields.clone(),
            stride: e.size.max(1),
            unit: e.size.max(1),
            raw: false,
        },
        None => {
            let (fields, stride) = format.cloned().unwrap_or_else(|| {
                (
                    vec![FieldLayout {
                        name: "value".into(),
                        ty: "f32".into(),
                        offset: 0,
                        size: 4,
                    }],
                    4,
                )
            });
            Layout {
                fields,
                stride,
                unit: 4,
                raw: true,
            }
        }
    }
}

impl Layout {
    /// How many rows a buffer of `size` bytes has.
    pub fn rows(&self, size: u64) -> u64 {
        size / self.stride.max(1)
    }

    /// The range of the model's elements that holds rows `first..first + n`.
    pub fn read_range(&self, first: u64, n: u64, size: u64) -> std::ops::Range<u64> {
        let len = size / self.unit.max(1);
        let start = (first * self.stride / self.unit).min(len);
        let end = ((first + n) * self.stride / self.unit).min(len);
        start..end
    }

    /// The first row a read of `rows` (in the model's elements) starts at.
    pub fn first_row(&self, rows: &std::ops::Range<u64>) -> u64 {
        rows.start * self.unit / self.stride.max(1)
    }
}

/// The short type shown in a column's header: `f32`, `vec3f`, `u32`.
fn short_ty(ty: &str) -> String {
    let t = ty.trim();
    if let Some(inner) = t.strip_prefix("atomic<").and_then(|r| r.strip_suffix('>')) {
        return format!("atomic {}", short_ty(inner));
    }
    match t.strip_prefix("vec").and_then(|r| {
        let n = r.chars().next()?;
        let inner = r[1..].strip_prefix('<')?.strip_suffix('>')?;
        Some((n, inner))
    }) {
        Some((n, "f32")) => format!("vec{n}f"),
        Some((n, "u32")) => format!("vec{n}u"),
        Some((n, "i32")) => format!("vec{n}i"),
        _ => t.to_string(),
    }
}

/// Whether a column holds numbers (and is aligned to the right).
fn numeric(ty: &str) -> bool {
    let t = ty.trim();
    let t = t
        .strip_prefix("atomic<")
        .and_then(|r| r.strip_suffix('>'))
        .unwrap_or(t);
    matches!(t, "f32" | "u32" | "i32") || t.starts_with("vec")
}

// ---- the page's state -------------------------------------------------------------------------------

/// What the page keeps between frames.
#[derive(Resource, Default, Debug)]
pub struct BuffersPanel {
    /// The buffers kept at the top of the list (by name).
    pub pinned: BTreeSet<String>,
    /// The format typed for a raw buffer (by name).
    pub formats: HashMap<String, String>,
    /// The `f32` column the histogram shows (by buffer name; the first one when missing).
    pub plot_column: HashMap<String, usize>,
    /// The selected row of the table.
    pub selected_row: Option<u64>,
    /// The rows of the list, in the list's order: indices into the model's buffers.
    pub order: Vec<usize>,
    /// The layout the table reads with.
    pub layout: Option<Layout>,
    format_error: Option<String>,
    card_key: Option<(AssetId<ShaderBuffer>, bool, bool, bool)>,
    table_key: Option<(AssetId<ShaderBuffer>, Layout, bool, u64)>,
    table_host: Option<Entity>,
    list_key: Option<(Vec<ItemRow>, Option<usize>)>,
    epoch: u32,
    table: Option<Entity>,
}

/// The format of buffer `b` the user typed, parsed.
fn format_of(panel: &BuffersPanel, b: &BufferEntry) -> Option<(Vec<FieldLayout>, u64)> {
    panel
        .formats
        .get(&b.name)
        .and_then(|f| parse_format(f).ok())
}

fn list_rows(model: &InspectorModel, panel: &BuffersPanel) -> (Vec<ItemRow>, Vec<usize>) {
    let mut order: Vec<usize> = (0..model.buffers.len()).collect();
    // Pinned first, the model's order otherwise.
    order.sort_by_key(|&i| !panel.pinned.contains(&model.buffers[i].name));
    let rows = order
        .iter()
        .map(|&i| {
            let b = &model.buffers[i];
            let l = layout_of(b, format_of(panel, b).as_ref());
            let pinned = panel.pinned.contains(&b.name);
            ItemRow {
                label: b.name.clone(),
                path: format!("{} rows · {}", l.rows(b.size), human(b.size)),
                badge: b
                    .element
                    .as_ref()
                    .map_or_else(|| "raw".to_string(), |e| e.type_name.to_string()),
                dirty: false,
                icon: if pinned { Icon::Pin } else { Icon::Buffers },
                tags: if b.element.is_some() {
                    TAG_TYPED
                } else {
                    TAG_RAW
                } | if b.consumers.is_empty() { 0 } else { TAG_USED },
            }
        })
        .collect();
    (rows, order)
}

/// A row of the buffer list was activated.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let id = {
        let order = &world.resource::<BuffersPanel>().order;
        let model = world.resource::<InspectorModel>();
        order
            .get(row as usize)
            .and_then(|&i| model.buffers.get(i))
            .map(|b| b.id)
    };
    if let Some(id) = id {
        world.write_message(InspectorUiCommand::SelectBuffer(id));
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    mut panel: ResMut<BuffersPanel>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    mut lists: Query<&mut ItemList>,
    children: Query<&Children>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Buffers), ui.details(Panel::Buffers)) else {
        return;
    };
    // The page was built again: the detail is gone, the read goes on until the new one asks.
    let mut epoch = panel.epoch;
    if ui.rebuilt(Panel::Buffers, &mut epoch) {
        panel.epoch = epoch;
        panel.card_key = None;
        panel.table_key = None;
        panel.list_key = None;
        panel.table = None;
        panel.table_host = None;
        ui.buffer_read = None;
    }
    if ui.panel != Panel::Buffers {
        return;
    }
    if ui
        .buffer
        .is_none_or(|id| !model.buffers.iter().any(|b| b.id == id))
    {
        let first = model.buffers.first().map(|b| b.id);
        if ui.buffer != first {
            ui.buffer = first;
        }
    }
    let (rows, order) = list_rows(&model, &panel);
    let selected = ui
        .buffer
        .and_then(|id| order.iter().position(|&i| model.buffers[i].id == id));
    if panel.list_key.as_ref() != Some(&(rows.clone(), selected)) {
        if let Ok(mut l) = lists.get_mut(list) {
            l.pillar = PILLAR;
            l.set(&rows, selected);
        }
        panel.order = order;
        panel.list_key = Some((rows, selected));
    }
    let Some(b) = ui
        .buffer
        .and_then(|id| model.buffers.iter().find(|b| b.id == id))
    else {
        return;
    };
    let layout = layout_of(b, format_of(&panel, b).as_ref());
    let readable = !b
        .view
        .as_ref()
        .and_then(|v| v.error.as_deref())
        .is_some_and(|e| e.contains("COPY_SRC"));
    let card_key = (b.id, readable, panel.pinned.contains(&b.name), layout.raw);
    let table_key = (b.id, layout.clone(), readable, b.size);
    if panel.layout.as_ref() != Some(&layout) {
        panel.layout = Some(layout.clone());
    }
    let new_card = panel.card_key != Some(card_key) || ui.buffer_read != Some(b.id);
    if new_card {
        if ui.buffer_read != Some(b.id)
            && let Some(old) = ui.buffer_read
        {
            out.write(InspectorCommand::StopReadBuffer { buffer: old });
        }
        if panel.card_key.is_none_or(|k| k.0 != b.id) {
            panel.selected_row = None;
        }
        clear(&mut commands, &children, detail);
        let host = build_detail(&mut commands, &theme, detail, b, &layout, &panel, readable);
        panel.table_host = host;
        panel.table = None;
        panel.table_key = None;
        panel.card_key = Some(card_key);
    }
    if panel.table_key.as_ref() != Some(&table_key) {
        if let Some(host) = panel.table_host {
            clear(&mut commands, &children, host);
            let t = build_table(&mut commands, &theme, host, b, &layout, &panel);
            panel.table = Some(t);
        }
        out.write(InspectorCommand::ReadBuffer {
            buffer: b.id,
            rows: layout.read_range(0, BUFFER_ROWS as u64, b.size),
        });
        ui.buffer_read = Some(b.id);
        panel.table_key = Some(table_key);
    }
}

/// Cells of the window that was read, the histogram and the info line.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    ui: Res<InspectorUi>,
    panel: Res<BuffersPanel>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    buffer_tables: Query<(Entity, &BufferTable)>,
    mut info: Query<(&mut Text, &mut TextColor), With<BufferInfoText>>,
    mut plots: Query<&mut Plot, With<BufferPlot>>,
    mut axes: Query<&mut Text, (With<PlotAxisText>, Without<BufferInfoText>)>,
    mut errors: Query<
        &mut Text,
        (
            With<FormatError>,
            Without<BufferInfoText>,
            Without<PlotAxisText>,
        ),
    >,
) {
    if ui.panel != Panel::Buffers || ui.buffer_read.is_none() {
        return;
    }
    if let Ok(mut t) = errors.single_mut() {
        let s = panel.format_error.clone().unwrap_or_default();
        if t.0 != s {
            t.0 = s;
        }
    }
    let Some(b) = ui
        .buffer
        .and_then(|id| model.buffers.iter().find(|b| b.id == id))
    else {
        return;
    };
    let layout = layout_of(b, format_of(&panel, b).as_ref());
    if let Some(view) = &b.view
        && let Ok((mut t, mut color)) = info.single_mut()
    {
        let s = if let Some(error) = &view.error {
            format!(
                "rows {}..{} of {} · {error}",
                layout.first_row(&view.rows),
                layout.first_row(&view.rows)
                    + (view.rows.end - view.rows.start) * layout.unit / layout.stride,
                layout.rows(b.size)
            )
        } else {
            let first = layout.first_row(&view.rows);
            format!(
                "rows {first}..{} of {} · frame {} · NaN/Inf in the rows read: {}",
                first + (view.rows.end - view.rows.start) * layout.unit / layout.stride,
                layout.rows(b.size),
                view.frame,
                view.nan_count
            )
        };
        if t.0 != s {
            t.0 = s;
        }
        let want = theme.color(if view.nan_count > 0 {
            token::STATUS_ERROR
        } else {
            token::TEXT_SECONDARY
        });
        if color.0 != want {
            color.0 = want;
        }
    }
    let Some((table, _)) = buffer_tables.iter().find(|(_, t)| t.0 == b.id) else {
        return;
    };
    let Ok((mut t, mut data)) = tables.get_mut(table) else {
        return;
    };
    if t.selected != panel.selected_row {
        t.selected = panel.selected_row;
    }
    let Some(view) = &b.view else { return };
    let stride = layout.stride as usize;
    if let Some(bytes) = &view.bytes {
        let first = layout.first_row(&view.rows);
        let tab = buffer_table::table(&layout.fields, bytes, stride, first);
        let new = VirtualTableData {
            first,
            cells: tab.rows,
        };
        if *data != new && first == t.first {
            *data = new;
        }
        let col = panel.plot_column.get(&b.name).copied().unwrap_or(0);
        let f32s: Vec<&FieldLayout> = layout.fields.iter().filter(|f| f.ty == "f32").collect();
        if let Ok(mut p) = plots.single_mut()
            && let Some(f) = f32s.get(col % f32s.len().max(1))
        {
            let samples: Vec<f32> = (0..bytes.len() / stride)
                .filter_map(|i| {
                    let at = i * stride + f.offset as usize;
                    bytes
                        .get(at..at + 4)
                        .map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]]))
                })
                .map(|v| if v.is_finite() { v.abs() } else { 0.0 })
                .collect();
            let max = samples.iter().copied().fold(0.0f32, f32::max);
            if p.samples != samples {
                p.samples = samples;
            }
            let range = Some((0.0, if max > 0.0 { max * 1.1 } else { 1.0 }));
            if p.range != range {
                p.range = range;
            }
            for mut a in &mut axes {
                let s = format!("{:.3}", range.map_or(1.0, |r| r.1));
                if a.0 != s {
                    a.0 = s;
                }
            }
        }
    }
}

/// Buffers tab hidden or inspector closed: stops the read (the detail is rebuilt, with a new
/// `ReadBuffer`, when the tab comes back).
pub(crate) fn stop_when_hidden(
    mut ui: ResMut<InspectorUi>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if ui.open && ui.panel == Panel::Buffers {
        return;
    }
    if let Some(old) = ui.buffer_read.take() {
        out.write(InspectorCommand::StopReadBuffer { buffer: old });
    }
}

/// The text of a row of the table as one line of tab-separated values.
fn row_text(data: &VirtualTableData, first: u64, row: u64) -> Option<String> {
    let i = row.checked_sub(data.first)? as usize;
    let _ = first;
    data.cells.get(i).map(|c| c.join("\t"))
}

/// `Cmd+C` over the Buffers page copies the selected row.
#[allow(clippy::too_many_arguments)]
pub(crate) fn copy_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    ui: Res<InspectorUi>,
    panel: Res<BuffersPanel>,
    focus: Option<Res<InputFocus>>,
    editables: Query<(), With<EditableText>>,
    tables: Query<&VirtualTableData, With<BufferTable>>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    let Some(keys) = keys else { return };
    if !ui.open
        || ui.panel != Panel::Buffers
        || !keys.just_pressed(KeyCode::KeyC)
        || !keys.any_pressed([
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
        ])
        || focus
            .as_ref()
            .and_then(|f| f.get())
            .is_some_and(|e| editables.contains(e))
    {
        return;
    }
    let (Some(row), Some(table)) = (panel.selected_row, panel.table) else {
        return;
    };
    if let Ok(data) = tables.get(table)
        && let Some(s) = row_text(data, data.first, row)
    {
        clip.copy(&s, system.as_deref_mut());
    }
}

// ---- the detail ---------------------------------------------------------------------------------------

fn build_detail(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    b: &BufferEntry,
    layout: &Layout,
    panel: &BuffersPanel,
    readable: bool,
) -> Option<Entity> {
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                ..column(6.0)
            },
            tid("buffers.card"),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Text::new(b.name.clone()),
        theme.text(TextRole::Title),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        ChildOf(card),
    ));
    let chips = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..row(6.0)
            },
            ChildOf(card),
        ))
        .id();
    spawn_chip(
        commands,
        theme,
        chips,
        &b.element.as_ref().map_or_else(
            || "raw bytes".to_string(),
            |e| format!("{} · {} B", e.wgsl, e.size),
        ),
        if b.element.is_some() {
            ChipTone::Info
        } else {
            ChipTone::Neutral
        },
        None,
    );
    spawn_chip(
        commands,
        theme,
        chips,
        &format!("{} rows · {}", layout.rows(b.size), human(b.size)),
        ChipTone::Neutral,
        None,
    );
    if b.cpu_copy {
        spawn_chip(commands, theme, chips, "CPU copy", ChipTone::Neutral, None);
    }
    if !b.consumers.is_empty() {
        commands.spawn((
            Text::new(format!("used by {}", b.consumers.join(", "))),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            ChildOf(card),
        ));
    }
    if !readable {
        // Nothing to read: the reason, and the one line that fixes it.
        let nope = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    padding: UiRect::all(Val::Px(10.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..column(6.0)
                },
                BackgroundColor(theme.color(token::STATUS_WARNING_DIM)),
                BorderColor::all(theme.color(token::STATUS_WARNING)),
                tid("buffers.unreadable"),
                ChildOf(card),
            ))
            .id();
        spawn_chip(
            commands,
            theme,
            nope,
            "not readable",
            ChipTone::Warn,
            Some(Icon::Lock),
        );
        commands.spawn((
            Text::new(
                "The inspector reads a buffer by copying it, and this one was created without COPY_SRC. Add BufferUsages::COPY_SRC where it is made.",
            ),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            ChildOf(nope),
        ));
        let b = spawn_button(
            commands,
            theme,
            nope,
            "buffers.copy_fix",
            "Copy BufferUsages::COPY_SRC",
            Some(Icon::Copy),
            None,
            ButtonKind::Secondary,
            PILLAR,
        );
        commands.entity(b).observe(
            |_: On<Activate>,
             mut clip: ResMut<KitClipboard>,
             mut system: Option<ResMut<bevy::clipboard::Clipboard>>| {
                clip.copy("BufferUsages::COPY_SRC", system.as_deref_mut());
            },
        );
    }
    // The info line.
    commands.spawn((
        Text::new(""),
        theme.text(TextRole::MonoSmall),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        BufferInfoText,
        tid("buffers.info"),
        ChildOf(card),
    ));
    // The format of a buffer with no reflection.
    if layout.raw {
        let f = spawn_search_field(
            commands,
            theme,
            card,
            "buffers.format",
            "Format: f32x3, u32, f32",
        );
        commands.entity(f).try_insert(FormatField(b.name.clone()));
        commands.spawn((
            Text::new(panel.format_error.clone().unwrap_or_default()),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::STATUS_ERROR)),
            FormatError,
            ChildOf(card),
        ));
    }
    if !readable {
        return None;
    }
    // The toolbar: go to row, pin, copy and export.
    let bar = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                width: Val::Percent(100.0),
                ..row(6.0)
            },
            ChildOf(card),
        ))
        .id();
    commands.spawn((
        Text::new("Row"),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        ChildOf(bar),
    ));
    let rows = layout.rows(b.size);
    let size = b.size;
    let goto = spawn_number_field(
        commands,
        theme,
        bar,
        "buffers.goto",
        NumberSpec {
            min: Some(0.0),
            max: Some(rows.saturating_sub(1) as f32),
            step: Some(1.0),
            precision: 0,
            integer: true,
            default: Some(0.0),
            pillar: PILLAR,
            ..default()
        },
        0.0,
    );
    commands.queue(move |w: &mut World| {
        if let Some(mut n) = w.get_mut::<Node>(goto) {
            n.width = Val::Px(110.0);
        }
    });
    commands.entity(goto).observe(
        move |ev: On<ValueChange<f32>>, mut panel: ResMut<BuffersPanel>, mut commands: Commands| {
            let rows = panel.layout.as_ref().map_or(rows, |l| l.rows(size));
            let Some(row) = go_to(&format!("{}", ev.value as u64), rows) else {
                return;
            };
            panel.selected_row = Some(row);
            if let Some(table) = panel.table {
                let first = window_for(row, BUFFER_ROWS as u64, rows);
                commands.queue(move |w: &mut World| scroll_to(w, table, first));
            }
        },
    );
    let pinned = panel.pinned.contains(&b.name);
    let pin = spawn_button(
        commands,
        theme,
        bar,
        "buffers.pin",
        if pinned { "Unpin" } else { "Pin" },
        Some(if pinned { Icon::Unpin } else { Icon::Pin }),
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    let name = b.name.clone();
    commands
        .entity(pin)
        .observe(move |_: On<Activate>, mut panel: ResMut<BuffersPanel>| {
            if !panel.pinned.remove(&name) {
                panel.pinned.insert(name.clone());
            }
        });
    for (id, label, icon, kind) in [
        ("buffers.copy_row", "Copy row", Icon::Copy, Export::Row),
        ("buffers.copy_csv", "Copy CSV", Icon::Copy, Export::CopyCsv),
        ("buffers.export_csv", "Export CSV", Icon::Save, Export::Csv),
        (
            "buffers.export_json",
            "Export JSON",
            Icon::Save,
            Export::Json,
        ),
    ]
    .map(|(a, b, c, d)| (a, b, c, d))
    {
        let btn = spawn_button(
            commands,
            theme,
            bar,
            id,
            label,
            Some(icon),
            None,
            ButtonKind::Ghost,
            PILLAR,
        );
        commands
            .entity(btn)
            .observe(move |_: On<Activate>, mut commands: Commands| {
                commands.queue(move |w: &mut World| export(w, kind));
            });
    }
    // The table and the histogram live in a host of their own: a new format rebuilds them and not
    // the field the format is typed in.
    let host = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..column(0.0)
            },
            ChildOf(parent),
            Name::new("buffer table host"),
        ))
        .id();
    Some(host)
}

/// The table and the histogram of `b` under `parent`; returns the table.
fn build_table(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    b: &BufferEntry,
    layout: &Layout,
    panel: &BuffersPanel,
) -> Entity {
    // The table.
    let mut cols: Vec<String> = vec!["#".into()];
    cols.extend(
        layout
            .fields
            .iter()
            .map(|f| format!("{} · {}", f.name, short_ty(&f.ty))),
    );
    let mut widths = vec![64.0];
    widths.extend(layout.fields.iter().map(|f| match f.ty.as_str() {
        t if t.starts_with("vec4") => 190.0,
        t if t.starts_with("vec3") => 150.0,
        t if t.starts_with("vec2") => 110.0,
        _ => 96.0,
    }));
    let mut right = vec![true];
    right.extend(layout.fields.iter().map(|f| numeric(&f.ty)));
    let titles: Vec<&str> = cols.iter().map(String::as_str).collect();
    let table = spawn_virtual_table_aligned(
        commands,
        theme,
        parent,
        &titles,
        &widths,
        &right,
        layout.rows(b.size),
        BUFFER_ROWS,
    );
    spawn_virtual_scrollbar(commands, theme, table, true);
    let id = b.id;
    let size = b.size;
    let lay = layout.clone();
    commands
        .entity(table)
        .insert((BufferTable(id), tid("buffers.table")))
        .observe(
            move |ev: On<TableScrolled>,
                  tables: Query<&VirtualTable>,
                  mut out: MessageWriter<InspectorCommand>| {
                if let Ok(t) = tables.get(ev.entity) {
                    let w = t.window();
                    out.write(InspectorCommand::ReadBuffer {
                        buffer: id,
                        rows: lay.read_range(w.start, w.end - w.start, size),
                    });
                }
            },
        )
        .observe(|ev: On<RowActivated>, mut panel: ResMut<BuffersPanel>| {
            panel.selected_row = Some(ev.row);
        });
    // The histogram of an `f32` column, with its range and a button to change the column.
    let f32s: Vec<&FieldLayout> = layout.fields.iter().filter(|f| f.ty == "f32").collect();
    if !f32s.is_empty() {
        let wrap = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                    ..column(4.0)
                },
                ChildOf(parent),
            ))
            .id();
        let head = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(8.0)
                },
                ChildOf(wrap),
            ))
            .id();
        let col = panel.plot_column.get(&b.name).copied().unwrap_or(0) % f32s.len();
        commands.spawn((
            Text::new(format!("Histogram of {} (the rows read)", f32s[col].name)),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            ChildOf(head),
        ));
        if f32s.len() > 1 {
            let n = f32s.len();
            let name = b.name.clone();
            let next = spawn_button(
                commands,
                theme,
                head,
                "buffers.plot_column",
                "Next column",
                Some(Icon::ChevronRight),
                None,
                ButtonKind::Ghost,
                PILLAR,
            );
            commands.entity(next).observe(
                move |_: On<Activate>, mut panel: ResMut<BuffersPanel>| {
                    let c = panel.plot_column.entry(name.clone()).or_default();
                    *c = (*c + 1) % n;
                },
            );
        }
        let body = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    column_gap: Val::Px(6.0),
                    ..default()
                },
                ChildOf(wrap),
            ))
            .id();
        let axis = commands
            .spawn((
                Node {
                    width: Val::Px(52.0),
                    height: Val::Px(54.0),
                    flex_shrink: 0.0,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::FlexEnd,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                ChildOf(body),
            ))
            .id();
        commands.spawn((
            Text::new("1"),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            PlotAxisText,
            ChildOf(axis),
        ));
        commands.spawn((
            Text::new("0"),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            ChildOf(axis),
        ));
        let p = spawn_plot(
            commands,
            body,
            Plot {
                mode: PlotMode::Bars,
                ..default()
            },
            440.0,
            54.0,
        );
        commands.entity(p).insert((
            BufferPlot,
            Node {
                flex_grow: 1.0,
                height: Val::Px(54.0),
                min_width: Val::Px(0.0),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                overflow: Overflow::clip(),
                ..default()
            },
        ));
    }
    table
}

/// What a toolbar button or a palette command does with the rows in view: the same function.
pub(crate) fn export(world: &mut World, kind: Export) {
    let Some(table) = world.resource::<BuffersPanel>().table else {
        return;
    };
    let Some(layout) = world.resource::<BuffersPanel>().layout.clone() else {
        return;
    };
    let selected_row = world.resource::<BuffersPanel>().selected_row;
    let name = {
        let ui = world.resource::<InspectorUi>();
        let model = world.resource::<InspectorModel>();
        ui.buffer
            .and_then(|id| model.buffers.iter().find(|b| b.id == id))
            .map(|b| b.name.clone())
    };
    let (Some(name), Some(first), Some(data)) = (
        name,
        world.get::<VirtualTable>(table).map(|t| t.first),
        world.get::<VirtualTableData>(table).cloned(),
    ) else {
        return;
    };
    let tab = buffer_table::Table {
        columns: std::iter::once("#".to_string())
            .chain(layout.fields.iter().map(|f| f.name.clone()))
            .collect(),
        rows: data.cells.clone(),
    };
    let copy = |world: &mut World, text: &str| {
        world.resource_scope(|w, mut clip: Mut<KitClipboard>| {
            let mut system = w.get_resource_mut::<bevy::clipboard::Clipboard>();
            clip.copy(text, system.as_deref_mut());
        });
    };
    match kind {
        Export::Row => {
            if let Some(r) = selected_row.and_then(|r| row_text(&data, data.first, r)) {
                copy(world, &r);
            }
        }
        Export::CopyCsv => copy(world, &tab.to_csv()),
        Export::Csv | Export::Json => {
            let (ext, text) = if kind == Export::Csv {
                ("csv", tab.to_csv())
            } else {
                ("json", tab.to_json())
            };
            let clean: String = name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let dir = std::path::Path::new(".prism").join("exports");
            let path = dir.join(format!(
                "{clean}_{first}-{}.{ext}",
                first + tab.rows.len() as u64
            ));
            let result = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, text));
            let toast = match result {
                Ok(()) => {
                    // The full path, and *Open* (the editor: `$PRISM_EDITOR`).
                    let shown = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    let id = world
                        .resource_mut::<crate::shell::notify::ToastEffects>()
                        .register(crate::shell::notify::ToastEffect::OpenFile(
                            shown.display().to_string(),
                        ));
                    ShowToast::success(
                        format!("Exported {} rows", tab.rows.len()),
                        shown.display().to_string(),
                    )
                    .action(id, "Open")
                }
                Err(e) => ShowToast::error("Could not export", e.to_string()),
            };
            world.commands().trigger(toast);
        }
    }
}

/// What a toolbar button does with the rows in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Export {
    Row,
    CopyCsv,
    Csv,
    Json,
}
