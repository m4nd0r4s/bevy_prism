//! `Tooltip` and `ContextMenu` (§3.4, §3.5): the delays, the dismissal, the placement, the single
//! shared tree, the menu at the pointer, its keyboard, its entity cost per entry, and the toasts
//! (§3.6). Time is paced at 50 ms per frame, so "500 ms" is ten frames.
//!
//!   cargo test -p prism_inspector --test kit_popups

mod common;

use std::sync::Arc;

use bevy::prelude::*;
use common::rig;
use prism_inspector::testing::{UiDriver, input};
use prism_inspector::theme::PrismTheme;
use prism_inspector::widgets::kit::menu::{self, MenuRoot};
use prism_inspector::widgets::kit::{
    ContextMenu, MenuChosen, MenuEntry, MenuItem, Severity, ShowToast, ToastAction, Toasts,
    Tooltip, TooltipState,
};

const WINDOW: Vec2 = Vec2::new(640.0, 400.0);

#[derive(Resource, Default)]
struct Log {
    chosen: Vec<(Entity, String)>,
    actions: Vec<String>,
}

fn button(
    commands: &mut Commands,
    theme: &PrismTheme,
    stage: Entity,
    id: &str,
    at: Vec2,
    size: Vec2,
    tip: Tooltip,
) -> Entity {
    use bevy::input_focus::tab_navigation::TabIndex;
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(at.x),
                top: Val::Px(at.y),
                width: Val::Px(size.x),
                height: Val::Px(size.y),
                ..default()
            },
            BackgroundColor(theme.color(prism_inspector::theme::token::FIELD_BG)),
            TabIndex(0),
            tip,
            prism_inspector::testing::TestId::new(id.to_string()),
            ChildOf(stage),
        ))
        .id()
}

fn ready(dpr: f32) -> Option<UiDriver> {
    let mut ui = rig("kit_popups", WINDOW, dpr)?;
    ui.world_mut().init_resource::<Log>();
    ui.world_mut()
        .add_observer(|ev: On<MenuChosen>, mut log: ResMut<Log>| {
            log.chosen.push((ev.entity, ev.id.to_string()));
        });
    ui.world_mut()
        .add_observer(|ev: On<ToastAction>, mut log: ResMut<Log>| {
            log.actions.push(ev.id.clone());
        });
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        let v = Vec2::new;
        button(c, &theme, stage, "mid", v(250.0, 150.0), v(120.0, 28.0),
            Tooltip::new("Mute").body("Pass the first input through unchanged, so you can compare.").kbd("M"));
        button(c, &theme, stage, "other", v(250.0, 220.0), v(120.0, 28.0), Tooltip::new("Other"));
        button(c, &theme, stage, "left", v(2.0, 150.0), v(60.0, 28.0),
            Tooltip::new("Left edge").body("A tooltip for a control at the left edge of the window that has to stay inside it, so it aligns to the control's start."));
        button(c, &theme, stage, "bottom", v(250.0, 366.0), v(120.0, 28.0), Tooltip::new("Bottom"));
        let menu_target = button(c, &theme, stage, "menu_target", v(300.0, 40.0), v(120.0, 40.0), Tooltip::new("Menu target"));
        c.entity(menu_target).insert(ContextMenu::new(vec![
            MenuEntry::new("copy", "Copy value").icon(prism_inspector::fonts::Icon::Copy).shortcut("⌘C").into(),
            MenuEntry::new("paste", "Paste value").disabled().into(),
            MenuItem::Separator,
            MenuEntry::new("more", "More").submenu(vec![
                MenuEntry::new("sub_a", "Sub A").into(),
                MenuEntry::new("sub_b", "Sub B").into(),
            ]).into(),
            MenuEntry::new("reset", "Reset to default").into(),
        ]));
    });
    ui.wait_frames(4);
    Some(ui)
}

fn visible(ui: &UiDriver) -> bool {
    ui.world().resource::<TooltipState>().is_visible()
}

/// Frames at 50 ms.
fn frames(ui: &mut UiDriver, ms: u32) {
    ui.wait_frames(ms / 50);
}

#[test]
fn the_tooltip_waits_500_ms_then_150_ms_and_alt_shows_it_at_once() {
    let Some(mut ui) = ready(1.0) else { return };
    // The pointer arrives; `move_to` runs two frames (100 ms).
    ui.hover("mid");
    frames(&mut ui, 300);
    assert!(!visible(&ui), "400 ms in: not yet");
    frames(&mut ui, 300);
    assert!(visible(&ui), "700 ms in: showing");
    ui.expect_text("tooltip.title", "Mute");
    ui.expect_text(
        "tooltip.text",
        "Pass the first input through unchanged, so you can compare.",
    );
    ui.expect_text("tooltip.kbd", "M");
    // Within a second of the last one, the next shows after 150 ms.
    ui.hover("other");
    assert!(!visible(&ui), "a new target hides the old tooltip");
    frames(&mut ui, 150);
    assert!(
        visible(&ui),
        "250 ms after the move (150 ms + the move's own frames)"
    );
    ui.expect_text("tooltip.title", "Other");
    // Well after, it is 500 ms again; with Alt held it is at once.
    ui.move_to(Vec2::new(5.0, 5.0));
    frames(&mut ui, 1500);
    assert!(!visible(&ui));
    ui.hold(&[KeyCode::AltLeft]);
    ui.hover("mid");
    assert!(visible(&ui), "Alt: no delay");
    ui.release_keys(&[KeyCode::AltLeft]);
}

#[test]
fn a_press_a_scroll_or_escape_hides_it_until_the_pointer_leaves() {
    let Some(mut ui) = ready(1.0) else { return };
    for how in 0..3 {
        ui.hover("mid");
        frames(&mut ui, 700);
        assert!(visible(&ui), "dismissal {how}: showing first");
        match how {
            0 => ui.press(bevy::picking::pointer::PointerButton::Primary),
            1 => {
                let at = ui.rect("mid").center();
                input::wheel(ui.world_mut(), at, 1.0);
                ui.wait_frames(2);
            }
            _ => ui.key(KeyCode::Escape),
        }
        assert!(!visible(&ui), "dismissal {how}: hidden");
        frames(&mut ui, 800);
        assert!(
            !visible(&ui),
            "dismissal {how}: and it stays hidden over the same control"
        );
        if how == 0 {
            ui.release(bevy::picking::pointer::PointerButton::Primary);
        }
        ui.move_to(Vec2::new(5.0, 5.0));
        frames(&mut ui, 1200);
    }
}

#[test]
fn the_tooltip_follows_keyboard_focus_after_the_delay() {
    let Some(mut ui) = ready(1.0) else { return };
    ui.world_mut()
        .resource_mut::<bevy::input_focus::InputFocusVisible>()
        .0 = true;
    ui.focus("other");
    frames(&mut ui, 300);
    assert!(!visible(&ui));
    frames(&mut ui, 300);
    assert!(visible(&ui), "shown on keyboard focus");
    ui.expect_text("tooltip.title", "Other");
}

#[test]
fn it_never_covers_its_control_stays_in_the_window_and_is_at_most_320_wide() {
    let Some(mut ui) = ready(1.0) else { return };
    for id in ["mid", "left", "bottom"] {
        ui.move_to(Vec2::new(5.0, 5.0));
        frames(&mut ui, 1500);
        ui.hover(id);
        frames(&mut ui, 700);
        assert!(visible(&ui), "{id}: showing");
        let tip = ui.rect("tooltip");
        let control = ui.rect(id);
        assert!(tip.width() <= 320.5, "{id}: {} px wide", tip.width());
        let overlap = tip.intersect(control);
        assert!(
            overlap.is_empty(),
            "{id}: covers its control: {tip:?} over {control:?}"
        );
        assert!(tip.min.x >= 0.0 && tip.min.y >= 0.0, "{id}: {tip:?}");
        assert!(
            tip.max.x <= WINDOW.x + 0.5 && tip.max.y <= WINDOW.y + 0.5,
            "{id}: {tip:?}"
        );
        if id == "bottom" {
            assert!(
                tip.max.y <= control.min.y + 0.5,
                "above a control at the bottom: {tip:?}"
            );
        }
    }
}

#[test]
fn there_is_one_tooltip_tree_of_at_most_eight_entities_and_none_leak() {
    let Some(mut ui) = ready(1.0) else { return };
    let before = ui.entity_count();
    for round in 0..4 {
        for id in ["mid", "other", "left"] {
            ui.hover(id);
            frames(&mut ui, 700);
            let _ = round;
        }
    }
    let after = ui.entity_count();
    println!("Tooltip: {} entities", after - before);
    assert!(
        after - before <= 8,
        "{} entities (budget 8)",
        after - before
    );
}

// ---- the context menu ---------------------------------------------------------------------------

fn open_with_pointer(ui: &mut UiDriver) {
    ui.right_click("menu_target");
    ui.wait_frames(2);
}

#[test]
fn a_secondary_click_opens_the_menu_at_the_pointer_and_choosing_closes_it() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = ready(dpr) else { return };
        let target = ui.rect("menu_target");
        open_with_pointer(&mut ui);
        let menu = ui.rect("menu");
        let at = target.center();
        assert!(
            (menu.min - at).abs().max_element() <= 2.0,
            "dpr {dpr}: opens with its corner at the pointer: {menu:?} for {at:?}"
        );
        ui.click("menu.copy");
        let target_e = ui.find("menu_target");
        let log = ui.world().resource::<Log>();
        assert_eq!(log.chosen.len(), 1);
        assert_eq!(log.chosen[0].1, "copy");
        assert_eq!(log.chosen[0].0, target_e);
        ui.wait_frames(2);
        assert!(!menu::is_open(ui.world_mut()), "choosing closes the menu");
    }
}

#[test]
fn the_menu_flips_near_the_edge_and_an_outside_press_or_escape_closes_it() {
    let Some(mut ui) = ready(1.0) else { return };
    // Near the bottom-right corner: it flips so that it stays in the window.
    ui.click_button_at(
        Vec2::new(630.0, 392.0),
        bevy::picking::pointer::PointerButton::Secondary,
    );
    // Nothing there has a menu: a secondary click on the stage does nothing.
    assert!(!menu::is_open(ui.world_mut()));
    let theme_hit = ui.rect("menu_target");
    let _ = theme_hit;
    // A menu target at the corner.
    let target = ui.find("menu_target");
    ui.world_mut().entity_mut(target).insert(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(560.0),
        top: Val::Px(340.0),
        width: Val::Px(80.0),
        height: Val::Px(60.0),
        ..default()
    });
    ui.wait_frames(3);
    ui.click_button_at(
        Vec2::new(630.0, 392.0),
        bevy::picking::pointer::PointerButton::Secondary,
    );
    ui.wait_frames(2);
    assert!(menu::is_open(ui.world_mut()));
    let m = ui.rect("menu");
    assert!(
        m.max.x <= WINDOW.x + 0.5 && m.max.y <= WINDOW.y + 0.5,
        "inside the window: {m:?}"
    );
    assert!(
        m.max.x <= 631.0 && m.max.y <= 393.0,
        "flipped to the left and up of the pointer: {m:?}"
    );
    // An outside press closes it and does not click through.
    ui.click_at(Vec2::new(100.0, 100.0));
    assert!(!menu::is_open(ui.world_mut()));
    assert!(ui.world().resource::<Log>().chosen.is_empty());
    // Escape closes it too.
    open_with_pointer(&mut ui);
    ui.wait_frames(2);
    ui.key(KeyCode::Escape);
    assert!(
        !menu::is_open(ui.world_mut()) || {
            ui.wait_frames(2);
            !menu::is_open(ui.world_mut())
        }
    );
}

#[test]
fn the_menu_is_keyboard_navigable_with_a_submenu_and_skips_disabled_entries() {
    let Some(mut ui) = ready(1.0) else { return };
    // The Menu key (Shift+F10) opens it under the focused control.
    ui.menu_key("menu_target");
    ui.wait_frames(2);
    assert!(menu::is_open(ui.world_mut()), "Shift+F10 opens the menu");
    let highlighted = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        let mut q = w.query::<&MenuRoot>();
        q.iter(w)
            .filter(|m| m.parent.is_none())
            .filter_map(|m| m.highlighted)
            .next()
    };
    ui.key(KeyCode::ArrowDown);
    assert_eq!(
        highlighted(&mut ui),
        Some(0),
        "Down highlights the first entry"
    );
    ui.key(KeyCode::ArrowDown);
    assert_eq!(
        highlighted(&mut ui),
        Some(3),
        "the disabled entry and the separator are skipped"
    );
    // Right opens the submenu.
    ui.key(KeyCode::ArrowRight);
    ui.wait_frames(2);
    let _ = ui.find("menu.sub_a");
    ui.key(KeyCode::ArrowDown);
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    let log = ui.world().resource::<Log>();
    assert_eq!(
        log.chosen.last().map(|c| c.1.as_str()),
        Some("sub_b"),
        "{:?}",
        log.chosen
    );
    assert!(
        !menu::is_open(ui.world_mut()),
        "choosing closes every level"
    );
    // Home, End, wrap, and Enter on a plain entry.
    ui.menu_key("menu_target");
    ui.wait_frames(2);
    ui.key(KeyCode::End);
    assert_eq!(highlighted(&mut ui), Some(4));
    ui.key(KeyCode::ArrowDown);
    assert_eq!(highlighted(&mut ui), Some(0), "wraps");
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    assert_eq!(
        ui.world()
            .resource::<Log>()
            .chosen
            .last()
            .map(|c| c.1.as_str()),
        Some("copy")
    );
    // Left closes a submenu, Escape closes the menu and focus returns to the control.
    ui.menu_key("menu_target");
    ui.wait_frames(2);
    ui.key(KeyCode::ArrowDown);
    ui.key(KeyCode::ArrowDown);
    ui.key(KeyCode::ArrowRight);
    ui.wait_frames(2);
    ui.key(KeyCode::ArrowLeft);
    ui.wait_frames(2);
    assert!(menu::is_open(ui.world_mut()));
    ui.key(KeyCode::Escape);
    ui.wait_frames(2);
    assert!(!menu::is_open(ui.world_mut()));
    let focus = ui.world().resource::<bevy::input_focus::InputFocus>().get();
    assert_eq!(
        focus,
        Some(ui.find("menu_target")),
        "focus returns to the control"
    );
    let _ = Arc::new(0);
}

#[test]
fn a_menu_costs_at_most_eight_entities_per_entry_and_leaves_nothing_behind() {
    let Some(mut ui) = ready(1.0) else { return };
    let before = ui.entity_count();
    open_with_pointer(&mut ui);
    let open = ui.entity_count() - before;
    let entries = 4;
    println!("ContextMenu: {open} entities for {entries} entries plus a separator");
    assert!(
        open <= 8 * entries + 8,
        "{open} entities (budget 8 per entry)"
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert_eq!(ui.entity_count(), before, "despawned on close");
}

// ---- toasts ---------------------------------------------------------------------------------------

fn toast_count(ui: &mut UiDriver) -> Vec<u32> {
    ui.world().resource::<Toasts>().visible()
}

#[test]
fn toasts_show_three_queue_the_rest_and_age_out_by_severity() {
    let Some(mut ui) = ready(1.0) else { return };
    for i in 0..5 {
        ui.world_mut()
            .trigger(ShowToast::info(format!("Info {i}"), "detail"));
    }
    ui.wait_frames(2);
    assert_eq!(toast_count(&mut ui).len(), 3, "at most three visible");
    assert_eq!(ui.world().resource::<Toasts>().waiting(), 2);
    // Info goes in 4 s: after 4.2 s the three are gone and the other two show.
    frames(&mut ui, 4200);
    assert_eq!(ui.world().resource::<Toasts>().waiting(), 0);
    assert_eq!(toast_count(&mut ui).len(), 2);
    frames(&mut ui, 4200);
    assert!(toast_count(&mut ui).is_empty());
    // A warning stays 8 s; an error until dismissed.
    ui.world_mut()
        .trigger(ShowToast::warning("Careful", "detail"));
    ui.world_mut().trigger(ShowToast::error("Broken", "detail"));
    frames(&mut ui, 5000);
    assert_eq!(toast_count(&mut ui).len(), 2, "5 s in: both");
    frames(&mut ui, 4000);
    assert_eq!(
        toast_count(&mut ui).len(),
        1,
        "the warning is gone, the error stays"
    );
    frames(&mut ui, 20000);
    assert_eq!(
        toast_count(&mut ui).len(),
        1,
        "an error stays until dismissed"
    );
    let _ = Severity::Error;
}

#[test]
fn a_repeated_toast_is_counted_and_an_action_and_close_work_by_pointer_and_keyboard() {
    let Some(mut ui) = ready(1.0) else { return };
    for _ in 0..3 {
        ui.world_mut()
            .trigger(ShowToast::error("Shader rejected", "grass.wesl:42:9").action("open", "Open"));
    }
    ui.wait_frames(3);
    let toasts = toast_count(&mut ui);
    assert_eq!(toasts.len(), 1, "counted, not stacked");
    let n = toasts[0];
    assert_eq!(ui.world().resource::<Toasts>().count_of(n), Some(3));
    ui.expect_text(&format!("toast.{n}.count"), "×3");
    // The action, by pointer.
    ui.click(&format!("toast.{n}.action"));
    assert_eq!(
        ui.world().resource::<Log>().actions,
        vec!["open".to_string()]
    );
    assert!(
        toast_count(&mut ui).is_empty(),
        "an action dismisses the toast"
    );
    // The close button, by keyboard.
    ui.world_mut()
        .trigger(ShowToast::info("Saved", "detail").action("undo", "Undo"));
    ui.wait_frames(3);
    let n = toast_count(&mut ui)[0];
    ui.focus(&format!("toast.{n}.action"));
    ui.key(KeyCode::Enter);
    assert_eq!(
        ui.world()
            .resource::<Log>()
            .actions
            .last()
            .map(String::as_str),
        Some("undo")
    );
    ui.world_mut().trigger(ShowToast::info("Again", "detail"));
    ui.wait_frames(3);
    let n = toast_count(&mut ui)[0];
    ui.click(&format!("toast.{n}.close"));
    assert!(toast_count(&mut ui).is_empty());
}

#[test]
fn a_toast_is_at_most_ten_entities_and_the_host_one() {
    let Some(mut ui) = ready(1.0) else { return };
    let before = ui.entity_count();
    ui.world_mut().trigger(
        ShowToast::error("Shader rejected", "detail")
            .action("open", "Open")
            .key("a"),
    );
    ui.world_mut().trigger(
        ShowToast::warning("Slow", "detail")
            .action("open", "Open")
            .key("b"),
    );
    ui.world_mut().trigger(
        ShowToast::info("Saved", "detail")
            .action("undo", "Undo")
            .key("c"),
    );
    ui.wait_frames(3);
    let total = ui.entity_count() - before;
    println!("Toast: {total} entities for three toasts and the host");
    assert!(
        total <= 3 * 10 + 1,
        "{total} entities (budget 10 each, 3 visible)"
    );
}
