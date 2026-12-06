//! `SplitView` (prism-az1.18) with **real pointers** at display scale 1 and 2, and the keyboard:
//! the resize cursor, the drag arithmetic in UI px, the limits, the slop, the double click, and the
//! keys. Resizing spawns nothing.
//!
//!   cargo test -p prism_inspector --test kit_split

mod common;

use bevy::prelude::*;
use bevy::window::SystemCursorIcon;
use common::rig;
use prism_inspector::testing::UiDriver;
use prism_inspector::theme::PrismTheme;
use prism_inspector::widgets::kit::split::{SplitHandle, spawn_split_view};
use prism_inspector::widgets::kit::{Axis, SplitChanged};

const SIZE: Vec2 = Vec2::new(600.0, 300.0);

#[derive(Resource, Default)]
struct Sizes(Vec<f32>);

fn ready(dpr: f32, axis: Axis) -> Option<UiDriver> {
    let mut ui = rig("kit_split", SIZE, dpr)?;
    ui.world_mut().init_resource::<Sizes>();
    ui.world_mut()
        .add_observer(|ev: On<SplitChanged>, mut s: ResMut<Sizes>| s.0.push(ev.size));
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        let parts = spawn_split_view(c, &theme, stage, "split", axis, 200.0, (100.0, 360.0));
        c.entity(stage).insert(Node {
            width: Val::Px(SIZE.x),
            height: Val::Px(SIZE.y),
            position_type: PositionType::Absolute,
            ..default()
        });
        c.entity(parts.root).insert(Node {
            flex_direction: if axis == Axis::Horizontal {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            },
            width: Val::Px(SIZE.x),
            height: Val::Px(SIZE.y),
            ..default()
        });
    });
    ui.wait_frames(4);
    Some(ui)
}

fn size_of_first(ui: &mut UiDriver, axis: Axis) -> f32 {
    let r = ui.rect("split.first");
    if axis == Axis::Horizontal {
        r.width()
    } else {
        r.height()
    }
}

#[test]
fn a_real_drag_resizes_the_zone_in_ui_px_at_two_scales_within_the_limits() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = ready(dpr, Axis::Horizontal) else {
            return;
        };
        assert!((size_of_first(&mut ui, Axis::Horizontal) - 200.0).abs() < 0.6);
        // The cursor: a column resize on the handle, the default away from it.
        let handle = ui.rect("split.handle");
        ui.hover("split.handle");
        assert_eq!(ui.cursor(), Some(SystemCursorIcon::ColResize), "dpr {dpr}");
        ui.move_to(Vec2::new(500.0, 250.0));
        assert_ne!(ui.cursor(), Some(SystemCursorIcon::ColResize));
        // Drag 60 px right: 260. The handle follows the pointer.
        let from = handle.center();
        ui.drag_hold(from, from + Vec2::new(60.0, 0.0));
        // Held, and far from the handle: the cursor stays a resize cursor.
        ui.move_to(from + Vec2::new(60.0, 140.0));
        assert_eq!(
            ui.cursor(),
            Some(SystemCursorIcon::ColResize),
            "kept during the drag, far away"
        );
        ui.move_to(from + Vec2::new(60.0, 0.0));
        ui.release(bevy::picking::pointer::PointerButton::Primary);
        let w = size_of_first(&mut ui, Axis::Horizontal);
        assert!((w - 260.0).abs() < 1.0, "dpr {dpr}: {w}");
        assert!(ui.rect("split.handle").center().x - (from.x + 60.0) < 1.0);
        // The handle followed the pointer, so it is still over it; away from it, the default.
        ui.move_to(Vec2::new(550.0, 250.0));
        assert_ne!(
            ui.cursor(),
            Some(SystemCursorIcon::ColResize),
            "default again after the release"
        );
        // The limits.
        let h = ui.rect("split.handle").center();
        ui.drag(h, h + Vec2::new(300.0, 0.0));
        assert!(
            (size_of_first(&mut ui, Axis::Horizontal) - 360.0).abs() < 1.0,
            "max"
        );
        let h = ui.rect("split.handle").center();
        ui.drag(h, h + Vec2::new(-500.0, 0.0));
        assert!(
            (size_of_first(&mut ui, Axis::Horizontal) - 100.0).abs() < 1.0,
            "min"
        );
        // A double click goes back to the default.
        ui.double_click("split.handle");
        assert!(
            (size_of_first(&mut ui, Axis::Horizontal) - 200.0).abs() < 1.0,
            "default"
        );
    }
}

#[test]
fn a_click_or_a_drag_under_the_slop_changes_nothing() {
    let Some(mut ui) = ready(1.0, Axis::Horizontal) else {
        return;
    };
    ui.click("split.handle");
    let h = ui.rect("split.handle").center();
    ui.drag(h, h + Vec2::new(2.0, 0.0));
    assert!(
        ui.world().resource::<Sizes>().0.is_empty(),
        "no SplitChanged: {:?}",
        ui.world().resource::<Sizes>().0
    );
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 200.0).abs() < 0.6);
}

#[test]
fn the_handle_has_a_keyboard() {
    let Some(mut ui) = ready(1.0, Axis::Horizontal) else {
        return;
    };
    ui.focus("split.handle");
    ui.key(KeyCode::ArrowRight);
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 208.0).abs() < 0.6);
    ui.key_with(KeyCode::ArrowRight, &[KeyCode::ShiftLeft]);
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 240.0).abs() < 0.6);
    ui.key(KeyCode::ArrowLeft);
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 232.0).abs() < 0.6);
    ui.key(KeyCode::End);
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 360.0).abs() < 0.6);
    ui.key(KeyCode::Home);
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 100.0).abs() < 0.6);
    ui.key(KeyCode::Enter);
    assert!((size_of_first(&mut ui, Axis::Horizontal) - 200.0).abs() < 0.6);
    // Only changes are reported.
    let n = ui.world().resource::<Sizes>().0.len();
    ui.key(KeyCode::Enter);
    assert_eq!(
        ui.world().resource::<Sizes>().0.len(),
        n,
        "no change, no event"
    );
}

#[test]
fn a_vertical_split_resizes_a_height_and_resizing_spawns_nothing() {
    let Some(mut ui) = ready(1.0, Axis::Vertical) else {
        return;
    };
    let before = ui.entity_count();
    let handle = ui.rect("split.handle");
    ui.hover("split.handle");
    assert_eq!(ui.cursor(), Some(SystemCursorIcon::RowResize));
    ui.drag(handle.center(), handle.center() + Vec2::new(0.0, 40.0));
    assert!((size_of_first(&mut ui, Axis::Vertical) - 240.0).abs() < 1.0);
    assert_eq!(
        ui.entity_count(),
        before,
        "no entity was spawned or despawned"
    );
    let e = ui.find("split.handle");
    assert!(ui.world().get::<SplitHandle>(e).is_some());
}
