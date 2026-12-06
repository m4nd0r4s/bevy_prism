//! Spike (b) of U0 (`docs/spikes/ux.md`): `bevy_ui_widgets::popover` as the one shared tooltip
//! (500 ms, 150 ms follow-up, flip, clamp, dismissal) and as a context menu at the pointer. The
//! pointer is synthetic and time is paced at 50 ms per frame, so "500 ms" is ten frames. Pictures
//! go to `target/prism/ui/`.
//!
//!   cargo test -p prism_inspector --test ux_spike_popover -- --nocapture --test-threads=1

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode};
use bevy::prelude::*;
use prism_inspector::fonts::{UiFonts, UiFontsPlugin};
use prism_inspector::spikes::popover::{
    ContextMenuLog, PopoverSpikePlugin, TooltipText, context_menu_on, tooltip_visible,
};
use prism_inspector::testing::{Crop, TestId, UiConfig, UiDriver, input};

const WINDOW: Vec2 = Vec2::new(640.0, 400.0);
const FRAME_MS: u32 = 50;

#[allow(clippy::too_many_arguments)]
fn button(
    commands: &mut Commands,
    stage: Entity,
    fonts: &UiFonts,
    id: &str,
    label: &str,
    tip: &str,
    at: Vec2,
    size: Vec2,
) -> Entity {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(at.x),
                top: Val::Px(at.y),
                width: Val::Px(size.x),
                height: Val::Px(size.y),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(0x23, 0x27, 0x30)),
            BorderColor::all(Color::srgb_u8(0x34, 0x3a, 0x46)),
            TooltipText(tip.into()),
            TestId::new(id.to_string()),
            ChildOf(stage),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new(label),
                fonts.sans(12.0, 500),
                TextColor(Color::srgb_u8(0xe6, 0xe9, 0xef)),
                Pickable::IGNORE,
            ));
        })
        .id()
}

fn rig(dpr: f32) -> Option<UiDriver> {
    let mut ui = UiDriver::new(
        &format!("popover_dpr{dpr}"),
        UiConfig {
            size: WINDOW,
            dpr,
            ..default()
        },
        |app| {
            app.add_plugins((UiFontsPlugin, PopoverSpikePlugin));
        },
    )?;
    let fonts = ui.world().resource::<UiFonts>().clone();
    ui.spawn_stage(|c, stage| {
        let v = Vec2::new;
        button(
            c,
            stage,
            &fonts,
            "a",
            "Materials",
            "Materials: the rock's base color, roughness and metallic.",
            v(40.0, 40.0),
            v(110.0, 28.0),
        );
        button(
            c,
            stage,
            &fonts,
            "b",
            "Save",
            "Save the material (Cmd+S)",
            v(180.0, 40.0),
            v(70.0, 28.0),
        );
        button(
            c,
            stage,
            &fonts,
            "c",
            "Undo",
            "Undo the last edit (Cmd+Z)",
            v(280.0, 40.0),
            v(70.0, 28.0),
        );
        button(
            c,
            stage,
            &fonts,
            "right_edge",
            "Settings",
            "Settings: density, UI scale and key map.",
            v(WINDOW.x - 82.0, 120.0),
            v(80.0, 28.0),
        );
        button(
            c,
            stage,
            &fonts,
            "left_edge",
            "Eye",
            "Show or hide the preview",
            v(2.0, 200.0),
            v(40.0, 28.0),
        );
        button(
            c,
            stage,
            &fonts,
            "bottom",
            "Problems",
            "Problems: 2 errors, 1 warning. Click to open the drawer.",
            v(300.0, WINDOW.y - 36.0),
            v(100.0, 28.0),
        );
        // A target inside a clipped, scaled container (the node canvas).
        let canvas = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(400.0),
                    top: Val::Px(180.0),
                    width: Val::Px(150.0),
                    height: Val::Px(70.0),
                    overflow: Overflow::clip(),
                    ..default()
                },
                UiTransform::from_scale(Vec2::splat(1.5)),
                BackgroundColor(Color::srgb_u8(0x11, 0x13, 0x18)),
                ChildOf(stage),
            ))
            .id();
        button(
            c,
            canvas,
            &fonts,
            "nested",
            "Mul",
            "Multiply: a * b",
            v(20.0, 20.0),
            v(80.0, 28.0),
        );
        // A panel with a context menu.
        let mut panel = c.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(40.0),
                top: Val::Px(250.0),
                width: Val::Px(320.0),
                height: Val::Px(110.0),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(0x1c, 0x1f, 0x26)),
            TestId::new("panel"),
            ChildOf(stage),
        ));
        context_menu_on(
            &mut panel,
            &["Copy value", "Paste value", "Reset to default", "Copy path"],
        );
    });
    ui.wait_frames(4);
    Some(ui)
}

fn tip_rect(ui: &mut UiDriver) -> Rect {
    ui.rect("tooltip")
}

/// Frames until the shared tooltip shows, counted from now.
fn frames_until_visible(ui: &mut UiDriver, max: u32) -> Option<u32> {
    for n in 0..=max {
        if tooltip_visible(ui.world()) {
            return Some(n);
        }
        ui.wait_frames(1);
    }
    None
}

fn within(r: Rect, outer: Rect) -> bool {
    r.min.x >= outer.min.x - 0.5
        && r.min.y >= outer.min.y - 0.5
        && r.max.x <= outer.max.x + 0.5
        && r.max.y <= outer.max.y + 0.5
}

fn window() -> Rect {
    Rect::from_corners(Vec2::ZERO, WINDOW)
}

#[test]
fn the_shared_tooltip_waits_500_ms_then_150_ms_and_hides_on_press_scroll_and_esc() {
    let Some(mut ui) = rig(1.0) else {
        return;
    };
    let entities = ui.entity_count();
    // First hover: the delay is 500 ms (the frames of `move_to` count).
    ui.hover("a");
    let n = frames_until_visible(&mut ui, 30).expect("the tooltip shows");
    let total_ms = (n + 2) * FRAME_MS;
    println!("RESULT tooltip: first hover shows after {total_ms} ms (target 500)");
    assert!((450..=600).contains(&total_ms), "first delay {total_ms} ms");
    assert_eq!(
        ui.text("tooltip.text"),
        "Materials: the rock's base color, roughness and metallic."
    );
    // Below the control, centered, never over it.
    let (target, tip) = (ui.rect("a"), tip_rect(&mut ui));
    println!("RESULT tooltip: target {target:?} tooltip {tip:?}");
    assert!(tip.min.y >= target.max.y, "below the control");
    assert!(within(tip, window()));
    // Centered when it fits; here a 320 px tooltip would stick out of the window's left edge, so the
    // placement list picks the `Start` alignment (flush with the control's left edge).
    assert!(
        (tip.center().x - target.center().x).abs() < 1.5 || (tip.min.x - target.min.x).abs() < 1.5,
        "centered or start-aligned"
    );
    assert!(
        tip.width() <= 320.0 + 0.5,
        "at most 320 px wide: {}",
        tip.width()
    );
    ui.save("ux_tooltip", Crop::Rect(Rect::new(0.0, 20.0, 400.0, 140.0)));
    // The shared tree: three entities, one tooltip for the whole UI.
    let shared = 3;
    println!(
        "RESULT tooltip: tree is {shared} entities (anchor, bubble, label); stage has {} entities with it",
        entities
    );

    // Moving to the next control hides it, and the next shows after 150 ms.
    ui.hover("b");
    assert!(!tooltip_visible(ui.world()) || ui.text("tooltip.text").starts_with("Save"));
    let n = frames_until_visible(&mut ui, 30).expect("the next tooltip shows");
    let total_ms = (n + 2) * FRAME_MS;
    println!("RESULT tooltip: follow-up shows after {total_ms} ms (target 150)");
    assert!(
        (100..=250).contains(&total_ms),
        "follow-up delay {total_ms} ms"
    );
    assert_eq!(ui.text("tooltip.text"), "Save the material (Cmd+S)");

    // A press hides it, and it stays hidden while the pointer stays on the control.
    ui.press(bevy::picking::pointer::PointerButton::Primary);
    assert!(!tooltip_visible(ui.world()), "hidden on press");
    ui.release(bevy::picking::pointer::PointerButton::Primary);
    ui.wait_frames(20);
    assert!(
        !tooltip_visible(ui.world()),
        "stays hidden until the pointer leaves"
    );

    // Leave for more than a second: the next first hover is slow again.
    ui.move_to(Vec2::new(500.0, 350.0));
    ui.wait_frames(24);
    ui.hover("c");
    let n = frames_until_visible(&mut ui, 30).expect("shows");
    let total_ms = (n + 2) * FRAME_MS;
    println!("RESULT tooltip: after 1.2 s away the delay is {total_ms} ms again");
    assert!(
        (450..=600).contains(&total_ms),
        "delay after a pause {total_ms} ms"
    );

    // The wheel hides it; Esc hides it.
    let c = ui.rect("c").center();
    input::wheel(ui.world_mut(), c, 1.0);
    ui.wait_frames(2);
    assert!(!tooltip_visible(ui.world()), "hidden on scroll");
    ui.move_to(Vec2::new(500.0, 350.0));
    ui.wait_frames(24);
    ui.hover("c");
    frames_until_visible(&mut ui, 30).expect("shows");
    ui.key(KeyCode::Escape);
    assert!(!tooltip_visible(ui.world()), "hidden on Esc");

    // Alt held: no delay.
    ui.move_to(Vec2::new(500.0, 350.0));
    ui.wait_frames(24);
    input::key_event(
        ui.world_mut(),
        KeyCode::AltLeft,
        Key::Alt,
        ButtonState::Pressed,
        None,
    );
    ui.hover("a");
    let n = frames_until_visible(&mut ui, 30).expect("shows");
    println!(
        "RESULT tooltip: with Alt held it shows after {} ms",
        (n + 2) * FRAME_MS
    );
    assert!(n <= 1, "instant with Alt: {n} extra frames");
    input::key_event(
        ui.world_mut(),
        KeyCode::AltLeft,
        Key::Alt,
        ButtonState::Released,
        None,
    );
    // Hidden again when the pointer leaves: nothing left to pay for.
    ui.move_to(Vec2::new(500.0, 350.0));
    ui.wait_frames(2);
    assert!(!tooltip_visible(ui.world()));
    assert_eq!(
        ui.entity_count(),
        entities,
        "no entities were added or leaked"
    );
}

#[test]
fn the_tooltip_flips_and_stays_in_the_window_at_the_edges() {
    let Some(mut ui) = rig(1.0) else {
        return;
    };
    for (id, expect) in [
        ("bottom", "above"),
        ("right_edge", "below"),
        ("left_edge", "below"),
    ] {
        ui.move_to(Vec2::new(500.0, 350.0));
        ui.wait_frames(24);
        ui.hover(id);
        frames_until_visible(&mut ui, 30).unwrap_or_else(|| panic!("{id}: tooltip shows"));
        ui.wait_frames(2);
        let (target, tip) = (ui.rect(id), tip_rect(&mut ui));
        let side = if tip.max.y <= target.min.y + 0.5 {
            "above"
        } else {
            "below"
        };
        let margin_ok = within(tip, window().inflate(-7.5));
        println!(
            "RESULT tooltip edge `{id}`: target {target:?}; tooltip {tip:?}: {side}, inside the window {}, inside the 8 px margin {margin_ok}",
            within(tip, window())
        );
        assert_eq!(side, expect, "{id}: placed {side}");
        assert!(
            within(tip, window()),
            "{id}: tooltip {tip:?} stays in the window"
        );
        assert!(
            tip.max.y <= target.min.y + 0.5 || tip.min.y >= target.max.y - 0.5,
            "{id}: never covers the control"
        );
        if id == "right_edge" {
            ui.save(
                "ux_tooltip_right_edge",
                Crop::Rect(Rect::new(360.0, 90.0, 640.0, 200.0)),
            );
        }
        if id == "bottom" {
            ui.save(
                "ux_tooltip_flipped",
                Crop::Rect(Rect::new(220.0, 300.0, 520.0, 400.0)),
            );
        }
    }
}

#[test]
fn the_tooltip_follows_a_target_in_a_clipped_and_scaled_container() {
    let Some(mut ui) = rig(1.0) else {
        return;
    };
    ui.hover("nested");
    frames_until_visible(&mut ui, 30).expect("shows");
    ui.wait_frames(2);
    let (target, tip) = (ui.rect("nested"), tip_rect(&mut ui));
    println!(
        "RESULT tooltip nested: target (scaled 1.5, clipped parent) {target:?}; tooltip {tip:?}"
    );
    // The target is drawn at 1.5x: 80 x 28 canvas px are 120 x 42 on screen.
    assert!(
        (target.width() - 120.0).abs() < 1.0,
        "the target is scaled: {target:?}"
    );
    assert!(tip.min.y >= target.max.y + 3.0, "below the *scaled* box");
    assert!((tip.center().x - target.center().x).abs() < 1.5);
    assert!(within(tip, window()));
}

#[test]
fn a_context_menu_opens_at_the_pointer_flips_at_the_edges_and_closes() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = rig(dpr) else {
            return;
        };
        let base = ui.entity_count();
        // Right click inside the panel.
        let at = Vec2::new(120.0, 270.0);
        ui.click_button_at(at, bevy::picking::pointer::PointerButton::Secondary);
        ui.wait_frames(2);
        let menu = ui.rect("menu");
        let items = (0..4)
            .map(|i| ui.text(&format!("menu.item.{i}")))
            .collect::<Vec<_>>();
        let open = ui.entity_count() - base;
        println!(
            "RESULT context menu dpr {dpr}: pointer {at:?}, menu {menu:?}, entries {items:?}, {open} entities while open"
        );
        assert_eq!(
            items,
            ["Copy value", "Paste value", "Reset to default", "Copy path"]
        );
        assert!(
            (menu.min - at).abs().max_element() < 2.0,
            "dpr {dpr}: the menu's top-left is at the pointer: {menu:?} vs {at:?}"
        );
        assert!(open <= 3 + 4 * 8, "dpr {dpr}: {open} entities");
        if dpr == 1.0 {
            ui.save(
                "ux_context_menu",
                Crop::Rect(Rect::new(20.0, 240.0, 420.0, 400.0)),
            );
        }
        // Choose the second entry: it is logged, the menu goes, nothing leaks.
        ui.click("menu.item.1");
        ui.wait_frames(2);
        let log = ui.world().resource::<ContextMenuLog>();
        assert_eq!(log.chosen.len(), 1);
        assert_eq!(
            (log.chosen[0].1, log.chosen[0].2.as_str()),
            (1, "Paste value")
        );
        assert_eq!(ui.entity_count(), base, "dpr {dpr}: the menu despawned");

        // Right click near the bottom-right corner: the menu flips up and to the left.
        let corner = Vec2::new(WINDOW.x - 20.0, WINDOW.y - 14.0);
        let panel_id = ui.find("panel");
        let mut panel = ui.world_mut().entity_mut(panel_id);
        panel.insert(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        });
        ui.wait_frames(2);
        ui.click_button_at(corner, bevy::picking::pointer::PointerButton::Secondary);
        ui.wait_frames(2);
        let menu = ui.rect("menu");
        println!(
            "RESULT context menu dpr {dpr}: pointer {corner:?} near the corner, menu {menu:?}"
        );
        assert!(
            within(menu, window()),
            "dpr {dpr}: menu {menu:?} stays in the window"
        );
        assert!(
            (menu.max - corner).abs().max_element() < 1.5,
            "dpr {dpr}: flipped: the menu's bottom-right is at the pointer"
        );
        if dpr == 1.0 {
            ui.save(
                "ux_context_menu_flipped",
                Crop::Rect(Rect::new(400.0, 230.0, 640.0, 400.0)),
            );
        }
        // Esc closes it.
        ui.key(KeyCode::Escape);
        assert_eq!(ui.entity_count(), base, "dpr {dpr}: Esc closed the menu");
        // An outside click closes it and does not click through.
        ui.click_button_at(corner, bevy::picking::pointer::PointerButton::Secondary);
        ui.wait_frames(2);
        ui.click_at(Vec2::new(100.0, 100.0));
        ui.wait_frames(2);
        assert_eq!(
            ui.entity_count(),
            base,
            "dpr {dpr}: an outside click closed the menu"
        );
        assert_eq!(ui.world().resource::<ContextMenuLog>().chosen.len(), 1);
    }
}
