//! Spike (c) of U0 (`docs/spikes/ux.md`): a splitter from `PointerDragStart/Drag/DragEnd` that
//! writes `Node.width`, with resize cursors, in front of a zone that holds a column of about 1,500
//! entities. The per-frame cost of resizing is measured in release by the `ux_spike_splitter`
//! example (this debug-build test only checks behavior and prints the debug numbers).
//!
//!   cargo test -p prism_inspector --test ux_spike_splitter -- --nocapture --test-threads=1

use std::time::Instant;

use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::window::SystemCursorIcon;
use prism_inspector::fonts::{UiFonts, UiFontsPlugin};
use prism_inspector::spikes::splitter::{Splitter, spawn_heavy_column, spawn_splitter};
use prism_inspector::testing::{Crop, TestId, UiConfig, UiDriver};

const WINDOW: Vec2 = Vec2::new(900.0, 420.0);
const DEFAULT: f32 = 520.0;
const ROWS: usize = 300;

fn rig(dpr: f32) -> Option<UiDriver> {
    let mut ui = UiDriver::new(
        &format!("splitter_dpr{dpr}"),
        UiConfig {
            size: WINDOW,
            dpr,
            ..default()
        },
        |app| {
            app.add_plugins(UiFontsPlugin);
        },
    )?;
    let fonts = ui.world().resource::<UiFonts>().clone();
    ui.spawn_stage(|c, stage| {
        let row = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                ChildOf(stage),
            ))
            .id();
        // The scene: takes what is left.
        c.spawn((
            Node {
                flex_grow: 1.0,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(0x0f, 0x10, 0x14)),
            TestId::new("split.scene"),
            ChildOf(row),
        ));
        let zone = c
            .spawn((
                Node {
                    width: Val::Px(DEFAULT),
                    flex_shrink: 0.0,
                    overflow: Overflow::hidden(),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(0x16, 0x18, 0x1d)),
                TestId::new("split.zone"),
            ))
            .id();
        // The handle is the zone's left edge: dragging left widens the zone.
        spawn_splitter(
            c,
            row,
            Splitter {
                zone,
                min: 360.0,
                max: 640.0,
                default: DEFAULT,
                grow: -1.0,
            },
        );
        c.entity(row).add_child(zone);
        spawn_heavy_column(c, zone, ROWS, &fonts);
    });
    ui.wait_frames(6);
    Some(ui)
}

fn zone_width(ui: &mut UiDriver) -> f32 {
    ui.rect("split.zone").width()
}

#[test]
fn the_handle_has_a_resize_cursor_and_drags_the_zone_within_its_limits() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = rig(dpr) else {
            return;
        };
        let label = format!("dpr {dpr}");
        let rows = ui.entity_count();
        println!(
            "RESULT splitter {label}: {rows} entities in the stage ({ROWS} rows of five, plus the shell)"
        );
        assert!(
            (zone_width(&mut ui) - DEFAULT).abs() < 0.6,
            "{label}: starts at {DEFAULT}"
        );
        // The cursor: default away from the handle, a column-resize cursor on it.
        ui.move_to(Vec2::new(100.0, 100.0));
        assert_eq!(
            ui.cursor(),
            Some(SystemCursorIcon::Default),
            "{label}: default away"
        );
        ui.hover("split.handle");
        assert_eq!(
            ui.cursor(),
            Some(SystemCursorIcon::ColResize),
            "{label}: on the handle"
        );
        if dpr == 1.0 {
            ui.save(
                "ux_splitter_hover",
                Crop::Rect(Rect::new(300.0, 0.0, 700.0, 140.0)),
            );
        }
        // A click that does not move changes nothing.
        let handle = ui.rect("split.handle").center();
        ui.click_at(handle);
        assert!(
            (zone_width(&mut ui) - DEFAULT).abs() < 0.6,
            "{label}: a click does not resize"
        );
        // Drag 100 px to the left: the zone is 100 px wider (the handle follows the pointer).
        ui.drag(handle, handle - Vec2::new(100.0, 0.0));
        let w = zone_width(&mut ui);
        println!("RESULT splitter {label}: dragged 100 px left, the zone went {DEFAULT} -> {w}");
        assert!((w - (DEFAULT + 100.0)).abs() < 0.6, "{label}: {w}");
        // The handle is where the pointer ended.
        let h = ui.rect("split.handle").center();
        assert!(
            (h.x - (handle.x - 100.0)).abs() < 0.6,
            "{label}: the handle followed: {h:?}"
        );
        // Limits.
        let handle = ui.rect("split.handle").center();
        ui.drag(handle, Vec2::new(0.0, handle.y));
        assert!(
            (zone_width(&mut ui) - 640.0).abs() < 0.6,
            "{label}: clamped to the maximum"
        );
        let handle = ui.rect("split.handle").center();
        ui.drag(handle, Vec2::new(WINDOW.x - 4.0, handle.y));
        assert!(
            (zone_width(&mut ui) - 360.0).abs() < 0.6,
            "{label}: clamped to the minimum"
        );
        // A double click restores the default.
        ui.double_click("split.handle");
        assert!(
            (zone_width(&mut ui) - DEFAULT).abs() < 0.6,
            "{label}: double click resets"
        );
        assert_eq!(
            ui.entity_count(),
            rows,
            "{label}: resizing spawns and despawns nothing"
        );
    }
}

#[test]
fn the_resize_cursor_stays_for_the_whole_drag_and_goes_when_it_ends() {
    let Some(mut ui) = rig(1.0) else {
        return;
    };
    let handle = ui.rect("split.handle").center();
    // Hold the drag with the pointer far from the handle: the cursor is still the resize cursor.
    ui.drag_hold(handle, handle - Vec2::new(150.0, -120.0));
    assert!(
        (ui.rect("split.handle").center().x - handle.x).abs() > 100.0,
        "the handle moved with the pointer"
    );
    ui.save(
        "ux_splitter_dragging",
        Crop::Rect(Rect::new(200.0, 0.0, 700.0, 160.0)),
    );
    ui.move_to(Vec2::new(60.0, 300.0));
    assert_eq!(
        ui.cursor(),
        Some(SystemCursorIcon::ColResize),
        "kept mid-drag, off the handle"
    );
    ui.release(PointerButton::Primary);
    ui.wait_frames(2);
    assert_eq!(
        ui.cursor(),
        Some(SystemCursorIcon::Default),
        "released: the default again"
    );
}

#[test]
fn what_resizing_costs_in_the_debug_build() {
    let Some(mut ui) = rig(1.0) else {
        return;
    };
    // Frames at rest, then frames in which the width changes every frame (what a drag does).
    let idle = time_frames(&mut ui, 60, |_, _| {});
    let handle = ui.rect("split.handle").center();
    ui.move_to(handle);
    ui.press(PointerButton::Primary);
    let drag = time_frames(&mut ui, 60, |ui, i| {
        let x = handle.x - 100.0 * (0.5 - 0.5 * (i as f32 * 0.2).cos());
        let from = ui.rect("split.handle").center();
        prism_inspector::testing::input::move_pointer(ui.world_mut(), from, Vec2::new(x, handle.y));
    });
    ui.release(PointerButton::Primary);
    println!(
        "RESULT splitter (debug build, headless, includes rendering): {ROWS}-row column, idle {idle:.2} ms/frame, resizing every frame {drag:.2} ms/frame"
    );
}

fn time_frames(ui: &mut UiDriver, n: u32, mut each: impl FnMut(&mut UiDriver, u32)) -> f32 {
    let t = Instant::now();
    for i in 0..n {
        each(ui, i);
        ui.wait_frames(1);
    }
    t.elapsed().as_secs_f32() * 1000.0 / n as f32
}
