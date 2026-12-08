//! The Buffers page (U9, prism-az1.11): typed columns, a format for raw bytes, go to row, pin, the
//! row copy, the CSV and JSON export, the unreadable empty state, the entity budget of a million
//! rows, and the goldens.
//!
//!   cargo test -p prism_inspector --test buffers_panel

mod common;

use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer};
use prism_gpu::GpuBufferDesc;
use prism_inspector::panels::buffers::{BUFFER_ROWS, BufferInfoText, BuffersPanel};
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::widgets::kit::{ItemList, KitClipboard};
use prism_inspector::widgets::{TableCell, VirtualTable, VirtualTableData};
use prism_inspector::{InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::InspectorModel;
use prism_inspector_core::buffer_table::Table;

fn le(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A buffer outside `GpuAssets` (no element type: the page decodes it with a format) of `n` rows
/// of `f32x3, u32`: `(i, 2i, 3i, i)`.
fn raw_buffer(ui: &mut UiDriver, name: &'static str, n: usize) -> AssetId<ShaderBuffer> {
    let mut bytes = Vec::new();
    for i in 0..n {
        bytes.extend(le(&[i as f32, 2.0 * i as f32, 3.0 * i as f32]));
        bytes.extend((i as u32).to_le_bytes());
    }
    raw_bytes(ui, name, bytes)
}

fn raw_bytes(ui: &mut UiDriver, name: &'static str, bytes: Vec<u8>) -> AssetId<ShaderBuffer> {
    let mut b = ShaderBuffer::from(bytes);
    b.buffer_usage |= BufferUsages::STORAGE | BufferUsages::COPY_SRC;
    b.label = name.into();
    // A uuid id: the registry of element types is process-wide and keyed by id, so an indexed id
    // could be the one another test gave a typed buffer.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0xB0F0_0000);
    let id: AssetId<ShaderBuffer> = AssetId::Uuid {
        uuid: bevy::asset::uuid::Uuid::from_u128(
            u128::from(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) << 64,
        ),
    };
    ui.world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .insert(id, b)
        .expect("a fresh id");
    id
}

fn typed_buffer(ui: &mut UiDriver, name: &'static str, n: usize) -> AssetId<ShaderBuffer> {
    let data: Vec<f32> = (0..n).map(|i| i as f32 * 0.5).collect();
    let b = ui.gpu().buffer_desc(
        GpuBufferDesc::from_data(data)
            .usage(BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST)
            .label(name),
    );
    let id = b.id();
    std::mem::forget(b);
    id
}

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, Vec2::new(1200.0, 1000.0), 1.0)?;
    ui.world_mut().resource_mut::<KitClipboard>().system = false;
    open_on(&mut ui, Panel::Buffers);
    Some(ui)
}

fn select(ui: &mut UiDriver, id: AssetId<ShaderBuffer>) {
    ui.wait_until("the buffer in the model", 90, |w| {
        w.resource::<InspectorModel>()
            .buffers
            .iter()
            .any(|b| b.id == id)
    });
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectBuffer(id));
    ui.wait_until("the rows", 90, |w| {
        w.resource::<InspectorModel>().buffers.iter().any(|b| {
            b.id == id
                && b.view
                    .as_ref()
                    .is_some_and(|v| v.bytes.is_some() || v.error.is_some())
        })
    });
    ui.wait_frames(6);
}

fn table(ui: &mut UiDriver) -> (Entity, VirtualTable, VirtualTableData) {
    let w = ui.world_mut();
    let mut q = w.query::<(
        Entity,
        &VirtualTable,
        &VirtualTableData,
        &prism_inspector::panels::buffers::BufferTable,
    )>();
    let (e, t, d, _) = q.iter(w).next().expect("the table");
    (e, t.clone(), d.clone())
}

fn texts(ui: &mut UiDriver) -> Vec<String> {
    let w = ui.world_mut();
    w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect()
}

#[test]
fn a_raw_buffer_is_decoded_by_the_format_the_user_types() {
    let Some(mut ui) = rig("buffers_format") else {
        return;
    };
    let id = raw_buffer(&mut ui, "raw_probe", 200);
    select(&mut ui, id);
    // Without a format: one `f32` column.
    let (_, t, _) = table(&mut ui);
    assert_eq!(t.columns, ["#", "value · f32"]);
    // 200 rows of 16 bytes, read as 4-byte words.
    assert_eq!(t.rows, 800);
    // The format string: columns, types and a row count of its own.
    ui.click("buffers.format.box");
    ui.type_text("f32x3, u32");
    ui.wait_frames(8);
    ui.wait_until("the table follows the format", 60, |w| {
        w.resource::<BuffersPanel>()
            .formats
            .contains_key("raw_probe")
    });
    ui.wait_frames(12);
    let (_, t, d) = table(&mut ui);
    assert_eq!(t.columns, ["#", "a · vec3f", "b · u32"]);
    assert_eq!(t.rows, 200);
    // Row 3 is (3, 6, 9) and 3; numbers are on the right.
    assert_eq!(d.cells[3], ["3", "3, 6, 9", "3"], "{:?}", d.cells);
    assert_eq!(t.right, [true, true, true]);
    // A bad format says why and keeps the last good one.
    ui.click("buffers.format.box");
    ui.type_text("f64");
    ui.wait_frames(6);
    assert!(
        texts(&mut ui)
            .iter()
            .any(|t| t.contains("the types are f32, u32 and i32")),
        "{:?}",
        texts(&mut ui)
    );
}

#[test]
fn go_to_row_pin_copy_and_export() {
    let Some(mut ui) = rig("buffers_tools") else {
        return;
    };
    let id = typed_buffer(&mut ui, "ramp", 5000);
    let other = typed_buffer(&mut ui, "aaa_first", 64);
    select(&mut ui, id);
    // Go to row 4000: the window scrolls there and the row is selected.
    ui.click("buffers.goto");
    ui.type_text("4000\n");
    ui.wait_until("the window moved", 90, |w| {
        let mut q = w.query::<&VirtualTable>();
        q.iter(w).any(|t| t.first > 3000 && t.first <= 4000)
    });
    ui.wait_frames(8);
    let (_, t, d) = table(&mut ui);
    assert_eq!(
        ui.world().resource::<BuffersPanel>().selected_row,
        Some(4000)
    );
    assert!(t.window().contains(&4000));
    let line = d.cells[(4000 - d.first) as usize].clone();
    assert_eq!(line, ["4000", "2000"]);
    // Copy row: a line of tab-separated values.
    ui.click("buffers.copy_row");
    ui.wait_frames(2);
    assert_eq!(ui.world().resource::<KitClipboard>().buffer, "4000\t2000");
    // Export the rows in view as CSV; the file reads back into the same table.
    let first = t.first;
    ui.click("buffers.export_csv");
    ui.wait_frames(4);
    let path = std::path::Path::new(".prism/exports")
        .join(format!("ramp_{first}-{}.csv", first + d.cells.len() as u64));
    let csv = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let back = Table::from_csv(&csv);
    assert_eq!(back.columns, ["#", "value"]);
    assert_eq!(back.rows, d.cells);
    ui.click("buffers.export_json");
    ui.wait_frames(4);
    let json = std::fs::read_to_string(path.with_extension("json")).unwrap();
    assert!(json.contains("\"#\": 4000"), "{json}");
    assert!(json.contains("\"value\": 2000"), "{json}");
    let _ = std::fs::remove_dir_all(".prism/exports");
    // Pin: the pinned buffer goes to the top of the list.
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Buffers)
        .unwrap();
    let names = |ui: &UiDriver| -> Vec<String> {
        ui.world()
            .get::<ItemList>(list)
            .unwrap()
            .rows
            .iter()
            .map(|r| r.label.clone())
            .collect()
    };
    let before = names(&ui);
    assert_ne!(before[0], "ramp");
    ui.click("buffers.pin");
    ui.wait_frames(8);
    assert_eq!(names(&ui)[0], "ramp");
    assert!(
        ui.world()
            .resource::<BuffersPanel>()
            .pinned
            .contains("ramp")
    );
    let _ = other;
}

#[test]
fn a_buffer_that_cannot_be_read_says_how_to_fix_it() {
    let Some(mut ui) = rig("buffers_unreadable") else {
        return;
    };
    let b = ui.gpu().buffer_desc(
        GpuBufferDesc::from_data(vec![1.0f32; 64])
            .usage(BufferUsages::STORAGE | BufferUsages::COPY_DST)
            .label("no_copy_src"),
    );
    let id = b.id();
    std::mem::forget(b);
    select(&mut ui, id);
    ui.wait_until("the card", 60, |w| {
        let mut q = w.query::<&Text>();
        q.iter(w).any(|t| t.0 == "not readable")
    });
    let t = texts(&mut ui);
    assert!(
        t.iter().any(|t| t.contains("BufferUsages::COPY_SRC")),
        "{t:?}"
    );
    assert!(
        t.iter().any(|t| t.contains("not readable (no COPY_SRC)")),
        "the info line: {t:?}"
    );
    ui.click("buffers.copy_fix");
    ui.wait_frames(2);
    assert_eq!(
        ui.world().resource::<KitClipboard>().buffer,
        "BufferUsages::COPY_SRC"
    );
    // No table to scroll.
    let w = ui.world_mut();
    assert_eq!(
        w.query::<&VirtualTable>()
            .iter(w)
            .filter(|t| t.columns.len() > 1 && t.columns[0] == "#")
            .count(),
        0
    );
}

#[test]
fn a_million_rows_cost_no_more_entities_than_a_thousand() {
    let Some(mut ui) = rig("buffers_budget") else {
        return;
    };
    let small = raw_buffer(&mut ui, "small", 250);
    select(&mut ui, small);
    ui.wait_frames(10);
    let n_small = ui.entity_count();
    let big = raw_buffer(&mut ui, "big", 250_000);
    select(&mut ui, big);
    ui.wait_frames(10);
    let n_big = ui.entity_count();
    assert!(
        n_big <= n_small + 8,
        "1M rows: {n_big} entities, 1k rows: {n_small}"
    );
    // The table has the rows of its window and no more.
    let (e, t, _) = table(&mut ui);
    assert_eq!(t.visible, BUFFER_ROWS);
    let w = ui.world_mut();
    let cells = w
        .query::<&TableCell>()
        .iter(w)
        .filter(|c| c.table == e)
        .count();
    assert_eq!(cells, BUFFER_ROWS * t.columns.len());
    // 250,000 elements of 16 bytes, read as 4-byte words.
    assert_eq!(t.rows, 1_000_000);
}

#[test]
fn the_buffers_page_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let Some(mut ui) = rig("buffers_golden") else {
        return;
    };
    let id = raw_buffer(&mut ui, "raw_probe", 200);
    select(&mut ui, id);
    ui.click("buffers.format.box");
    ui.type_text("f32x3, u32");
    ui.wait_frames(24);
    // The info line counts the frames: it is never the same twice.
    let w = ui.world_mut();
    let mut q = w.query_filtered::<&mut Node, With<BufferInfoText>>();
    for mut n in q.iter_mut(w) {
        n.display = Display::None;
    }
    ui.wait_frames(4);
    ui.golden(
        "buffers_comfortable_table",
        Crop::Id("buffers.table", 0.0),
        tol,
    );
    let _ = BufferInfoText;
}

/// az1.112: the table of `grass_buffers.png` lost the first component of a `vec3f` on its left
/// and cut its last column on the right. Now a column is as wide as its widest value, a value
/// that cannot fit ends in `…`, and a table wider than its box slides sideways: the layout walker
/// finds no clipped text in any cell at three zone widths.
#[test]
fn table_columns_fit_their_values_and_scroll_sideways() {
    use prism_inspector::testing::layout;
    let Some(mut ui) = rig("buffers_columns") else {
        return;
    };
    // `position: vec3f` of wide values, a `lean: f32`, and an id.
    let mut bytes = Vec::new();
    for i in 0..60u32 {
        let k = i as f32;
        bytes.extend(le(&[
            6.0 + k,
            -0.2159 - k * 0.001,
            -31.9578 - k * 7.3125,
            -0.123_456 * k,
        ]));
        bytes.extend(i.to_le_bytes());
    }
    let id = raw_bytes(&mut ui, "positions", bytes);
    select(&mut ui, id);
    ui.click("buffers.format.box");
    ui.type_text("f32x3, f32, u32");
    ui.wait_frames(40);
    let mut report = Vec::new();
    let mut scrolled_at_360 = false;
    for width in [960.0_f32, 520.0, 360.0] {
        ui.world_mut()
            .write_message(InspectorUiCommand::ZoneWidth(width));
        ui.wait_frames(40);
        let (e, t, d) = table(&mut ui);
        assert!(t.fit, "the Buffers table fits its columns");
        let widest = d
            .cells
            .iter()
            .map(|r| r[1].len())
            .max()
            .expect("rows are read");
        assert!(widest >= 18, "the position column holds `x, y, z` values");
        for v in layout::check(ui.world_mut(), e, 24.0) {
            report.push(format!("{width}: {v}"));
        }
        // The cells show their whole values (no ellipsis) while the column is under its cap.
        let shown: Vec<String> = {
            let w = ui.world_mut();
            w.query::<(&TableCell, &Text)>()
                .iter(w)
                .filter(|(c, _)| c.table == e && c.column == 1)
                .map(|(_, t)| t.0.clone())
                .collect()
        };
        assert!(
            shown
                .iter()
                .all(|s| !s.contains('…') && (s.is_empty() || s.matches(',').count() == 2)),
            "{width}: the position cells show x, y and z: {shown:?}"
        );
        // A table wider than its box slides: the thumb is there and a sideways wheel moves it.
        let total = prism_inspector::widgets::virtual_table::total_width(&t);
        let view = ui.rect_of(e).width();
        if total > view + 1.0 {
            assert!(width < 600.0, "{width}: {total} > {view}");
            let before = t.scroll_x;
            let at = ui.rect_of(e).center();
            ui.move_to(at);
            ui.wait_frames(2);
            prism_inspector::testing::input::wheel_x(ui.world_mut(), at, -3.0);
            ui.wait_frames(8);
            let (_, t2, _) = table(&mut ui);
            assert!(
                t2.scroll_x > before,
                "{width}: scroll_x {before} -> {}",
                t2.scroll_x
            );
            scrolled_at_360 = true;
            for v in layout::check(ui.world_mut(), e, 24.0) {
                report.push(format!("{width} scrolled: {v}"));
            }
        }
    }
    assert!(scrolled_at_360, "the table is wider than the narrow zone");
    report.sort();
    report.dedup();
    assert!(
        report.is_empty(),
        "{} violations:\n{}",
        report.len(),
        report.join("\n")
    );
}
