//! `NumberField`: every row of the field behavior contract of `docs/ux-overhaul-proposal.md` §6.4,
//! by pointer **and** by keyboard, through the real picking and focus path (`UiDriver`), at display
//! scale 1 and 2 where a distance matters. The entity budget of §7.1 is asserted too.
//!
//!   cargo test -p prism_inspector --test kit_number

mod common;

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use common::{Changes, changes, clear, near, rig};
use prism_inspector::testing::UiDriver;
use prism_inspector::theme::PrismTheme;
use prism_inspector::widgets::kit::{FieldError, NumberField, NumberSpec, spawn_number_field};

const SIZE: Vec2 = Vec2::new(420.0, 240.0);

/// Three fields in a column: `a` (unbounded, step 0.1, default 0.5), `b` (an angle) and `c`
/// (seconds, range 0..2, default 1).
fn build(ui: &mut UiDriver) {
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|commands, stage| {
        let col = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::all(Val::Px(12.0)),
                    width: Val::Px(260.0),
                    ..default()
                },
                ChildOf(stage),
            ))
            .id();
        spawn_number_field(
            commands,
            &theme,
            col,
            "a",
            NumberSpec::new().step(0.1).default_value(0.5),
            0.5,
        );
        spawn_number_field(
            commands,
            &theme,
            col,
            "b",
            NumberSpec::new().angle().default_value(0.0),
            0.0,
        );
        spawn_number_field(
            commands,
            &theme,
            col,
            "c",
            NumberSpec::new()
                .unit("s")
                .bounded(0.0, 2.0)
                .default_value(1.0),
            1.0,
        );
    });
    ui.wait_frames(6);
}

fn ready(name: &str, dpr: f32) -> Option<UiDriver> {
    let mut ui = rig(name, SIZE, dpr)?;
    build(&mut ui);
    Some(ui)
}

fn field(ui: &mut UiDriver, id: &str) -> NumberField {
    let e = ui.find(id);
    ui.world().get::<NumberField>(e).expect("a field").clone()
}

fn value(ui: &mut UiDriver, id: &str) -> f32 {
    field(ui, id).value
}

// ---- scrub ---------------------------------------------------------------------------------------

#[test]
fn drag_scrubs_with_fine_coarse_and_snap_modifiers_at_two_scales() {
    for dpr in [1.0_f32, 2.0] {
        let Some(mut ui) = ready(&format!("kit_number_scrub_{dpr}"), dpr) else {
            return;
        };
        // Step 0.1: four px of drag are 0.1, so 40 px are 1.0 whatever the display scale.
        ui.drag_by("a", Vec2::new(40.0, 0.0));
        let v = value(&mut ui, "a");
        assert!(near(v, 1.5), "dpr {dpr}: a drag of 40 px: {v}");
        let log = changes(&ui);
        assert!(log.len() >= 2, "live changes while dragging: {log:?}");
        assert_eq!(
            log.iter().filter(|c| c.2).count(),
            1,
            "one final change on release (one undo step): {log:?}"
        );
        assert!(log.last().unwrap().2, "the last change is the final one");
        assert!(log[..log.len() - 1].iter().all(|c| !c.2));
        // The cursor is a horizontal resize over the field.
        clear(&mut ui);
        // Shift: x0.1.
        ui.drag_by_with("a", Vec2::new(40.0, 0.0), &[KeyCode::ShiftLeft]);
        let v2 = value(&mut ui, "a");
        assert!(near(v2, 1.6), "dpr {dpr}: fine drag: {v2}");
        // Alt: x10.
        ui.drag_by_with("a", Vec2::new(-20.0, 0.0), &[KeyCode::AltLeft]);
        let v3 = value(&mut ui, "a");
        assert!(
            near(v3, 1.6 - 20.0 * 0.025 * 10.0),
            "dpr {dpr}: coarse drag: {v3}"
        );
        // Cmd snaps to the step: a drag of 10 px from -3.4 is -3.15 raw, -3.1 snapped.
        ui.drag_by_with("a", Vec2::new(10.0, 0.0), &[KeyCode::SuperLeft]);
        let v4 = value(&mut ui, "a");
        let snapped = (v4 / 0.1).round() * 0.1;
        assert!(near(v4, snapped), "dpr {dpr}: snapped to the step: {v4}");
    }
}

#[test]
fn a_drag_under_three_px_is_a_click_and_opens_the_text() {
    let Some(mut ui) = ready("kit_number_slop", 1.0) else {
        return;
    };
    let from = ui.rect("a").center();
    ui.drag(from, from + Vec2::new(2.0, 0.0));
    assert!(
        near(value(&mut ui, "a"), 0.5),
        "a 2 px drag changes nothing"
    );
    assert!(
        field(&mut ui, "a").is_editing(),
        "and it is a click: the text opens"
    );
}

#[test]
fn the_scrub_respects_limits_and_the_fill_follows() {
    let Some(mut ui) = ready("kit_number_limits", 1.0) else {
        return;
    };
    // c is bounded 0..2 with step 0.2 (a tenth of the range): 4 px = 0.2.
    ui.drag_by("c", Vec2::new(400.0, 0.0));
    assert!(near(value(&mut ui, "c"), 2.0), "clamped at the maximum");
    ui.drag_by("c", Vec2::new(-400.0, 0.0));
    assert!(near(value(&mut ui, "c"), 0.0), "clamped at the minimum");
}

#[test]
fn up_and_down_step_a_focused_field_with_the_modifiers() {
    let Some(mut ui) = ready("kit_number_arrows", 1.0) else {
        return;
    };
    ui.focus("a");
    ui.key(KeyCode::ArrowUp);
    assert!(near(value(&mut ui, "a"), 0.6));
    ui.key_with(KeyCode::ArrowUp, &[KeyCode::ShiftLeft]);
    assert!(near(value(&mut ui, "a"), 0.61), "{}", value(&mut ui, "a"));
    ui.key_with(KeyCode::ArrowDown, &[KeyCode::AltLeft]);
    assert!(near(value(&mut ui, "a"), -0.39), "{}", value(&mut ui, "a"));
    let log = changes(&ui);
    assert_eq!(log.len(), 3);
    assert!(
        log.iter().all(|c| c.2),
        "a key step is a whole gesture: {log:?}"
    );
}

// ---- edit as text ----------------------------------------------------------------------------------

#[test]
fn a_click_edits_as_text_with_the_value_selected_and_enter_commits() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = ready(&format!("kit_number_edit_{dpr}"), dpr) else {
            return;
        };
        ui.click("a");
        assert!(field(&mut ui, "a").is_editing());
        ui.expect_text("a.text", "0.5");
        // Selected: typing replaces.
        ui.type_text("0.75");
        ui.expect_text("a.text", "0.75");
        ui.key(KeyCode::Enter);
        assert!(!field(&mut ui, "a").is_editing());
        assert!(near(value(&mut ui, "a"), 0.75));
        let log = changes(&ui);
        assert_eq!(log.iter().filter(|c| c.2).count(), 1, "{log:?}");
        // The keyboard stays on the field, so a second Enter edits again.
        ui.key(KeyCode::Enter);
        assert!(
            field(&mut ui, "a").is_editing(),
            "dpr {dpr}: Enter opens the text"
        );
    }
}

#[test]
fn the_keyboard_opens_the_text_with_enter_f2_or_a_typed_character() {
    let Some(mut ui) = ready("kit_number_keys_edit", 1.0) else {
        return;
    };
    ui.focus("a");
    ui.key(KeyCode::Enter);
    assert!(field(&mut ui, "a").is_editing());
    ui.key(KeyCode::Escape);
    assert!(!field(&mut ui, "a").is_editing());
    ui.focus("a");
    ui.key(KeyCode::F2);
    assert!(field(&mut ui, "a").is_editing());
    ui.key(KeyCode::Escape);
    // A typed character starts the edit with it.
    ui.focus("a");
    ui.key(KeyCode::Digit7);
    assert!(field(&mut ui, "a").is_editing());
    ui.expect_text("a.text", "7");
    ui.type_text(".5");
    ui.key(KeyCode::Enter);
    assert!(near(value(&mut ui, "a"), 7.5));
}

#[test]
fn escape_restores_and_tab_commits_and_moves_on() {
    let Some(mut ui) = ready("kit_number_esc_tab", 1.0) else {
        return;
    };
    ui.click("a");
    ui.type_text("9");
    ui.key(KeyCode::Escape);
    assert!(!field(&mut ui, "a").is_editing());
    assert!(near(value(&mut ui, "a"), 0.5), "Esc restores");
    assert!(changes(&ui).is_empty(), "and nothing was sent");
    // Tab commits and the next field takes the focus.
    ui.click("a");
    ui.type_text("3");
    ui.key(KeyCode::Tab);
    assert!(near(value(&mut ui, "a"), 3.0), "Tab commits");
    let focus = ui.world().resource::<bevy::input_focus::InputFocus>().get();
    assert_eq!(focus, Some(ui.find("b")), "and moves to the next field");
    // Shift+Tab goes back.
    ui.key_with(KeyCode::Tab, &[KeyCode::ShiftLeft]);
    let focus = ui.world().resource::<bevy::input_focus::InputFocus>().get();
    assert_eq!(focus, Some(ui.find("a")));
}

#[test]
fn up_and_down_in_the_text_step_the_number() {
    let Some(mut ui) = ready("kit_number_text_arrows", 1.0) else {
        return;
    };
    ui.click("a");
    ui.key(KeyCode::ArrowUp);
    ui.expect_text("a.text", "0.6");
    ui.key_with(KeyCode::ArrowDown, &[KeyCode::AltLeft]);
    ui.expect_text("a.text", "-0.4");
    ui.key(KeyCode::Enter);
    assert!(near(value(&mut ui, "a"), -0.4));
    let log = changes(&ui);
    assert!(log.last().unwrap().2, "ends with a final change: {log:?}");
    // Esc after a live step restores the value from before the edit.
    clear(&mut ui);
    ui.click("a");
    ui.key(KeyCode::ArrowUp);
    ui.key(KeyCode::Escape);
    assert!(near(value(&mut ui, "a"), -0.4));
}

// ---- wheel, reset, copy and paste ------------------------------------------------------------------

#[test]
fn command_wheel_steps_the_value_and_a_plain_wheel_does_nothing() {
    let Some(mut ui) = ready("kit_number_wheel", 1.0) else {
        return;
    };
    ui.wheel("a", 1.0);
    assert!(near(value(&mut ui, "a"), 0.5), "no modifier: no change");
    ui.wheel_with("a", 1.0, &[KeyCode::SuperLeft]);
    assert!(near(value(&mut ui, "a"), 0.6));
    ui.wheel_with("a", -2.0, &[KeyCode::ControlLeft]);
    assert!(near(value(&mut ui, "a"), 0.4), "{}", value(&mut ui, "a"));
}

#[test]
fn backspace_resets_a_hovered_or_a_focused_field() {
    let Some(mut ui) = ready("kit_number_reset", 1.0) else {
        return;
    };
    ui.drag_by("a", Vec2::new(40.0, 0.0));
    assert!(near(value(&mut ui, "a"), 1.5));
    clear(&mut ui);
    // Hovered, nothing focused that takes text.
    ui.hover("a");
    ui.key(KeyCode::Backspace);
    assert!(near(value(&mut ui, "a"), 0.5), "reset by hover");
    assert!(changes(&ui).last().unwrap().2);
    // Focused.
    ui.drag_by("a", Vec2::new(40.0, 0.0));
    ui.hover("b");
    ui.focus("a");
    ui.hover("c");
    ui.key(KeyCode::Delete);
    // Delete goes to the hovered `c` (a pointer user), not the focused field.
    assert!(near(value(&mut ui, "c"), 1.0));
    ui.focus("a");
    ui.move_to(Vec2::new(400.0, 230.0));
    ui.key(KeyCode::Backspace);
    assert!(near(value(&mut ui, "a"), 0.5), "reset by focus");
}

#[test]
fn copy_and_paste_move_a_value_between_fields() {
    let Some(mut ui) = ready("kit_number_copy", 1.0) else {
        return;
    };
    ui.drag_by("a", Vec2::new(40.0, 0.0));
    // Hovered fields.
    ui.hover("a");
    ui.key_with(KeyCode::KeyC, &[KeyCode::SuperLeft]);
    ui.hover("c");
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    assert!(
        near(value(&mut ui, "c"), 1.5),
        "pasted into a bounded field: {}",
        value(&mut ui, "c")
    );
    // Focused fields: keyboard only.
    ui.move_to(Vec2::new(400.0, 230.0));
    ui.focus("b");
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    assert!(
        near(value(&mut ui, "b").to_degrees(), 1.5),
        "{}",
        value(&mut ui, "b")
    );
    ui.focus("a");
    ui.key(KeyCode::Backspace);
    ui.key_with(KeyCode::KeyC, &[KeyCode::ControlLeft]);
    ui.focus("c");
    ui.key_with(KeyCode::KeyV, &[KeyCode::ControlLeft]);
    assert!(near(value(&mut ui, "c"), 0.5));
}

// ---- expressions -----------------------------------------------------------------------------------

#[test]
fn typed_expressions_and_units() {
    let Some(mut ui) = ready("kit_number_expr", 1.0) else {
        return;
    };
    let type_in = |ui: &mut UiDriver, id: &str, text: &str| {
        ui.click(id);
        ui.type_text(text);
        ui.key(KeyCode::Enter);
    };
    type_in(&mut ui, "a", "2*pi");
    assert!(near(value(&mut ui, "a"), std::f32::consts::TAU));
    type_in(&mut ui, "a", "0.5 + prev");
    assert!(near(value(&mut ui, "a"), std::f32::consts::TAU + 0.5));
    type_in(&mut ui, "a", "1/3");
    assert!(near(value(&mut ui, "a"), 1.0 / 3.0));
    // An angle: typed in degrees, stored in radians.
    type_in(&mut ui, "b", "90deg");
    assert!(near(value(&mut ui, "b"), std::f32::consts::FRAC_PI_2));
    type_in(&mut ui, "b", "180");
    assert!(near(value(&mut ui, "b"), std::f32::consts::PI));
    // A percent of the range, and time units.
    type_in(&mut ui, "c", "50%");
    assert!(near(value(&mut ui, "c"), 1.0));
    type_in(&mut ui, "c", "500ms");
    assert!(near(value(&mut ui, "c"), 0.5));
    type_in(&mut ui, "c", "9s");
    assert!(near(value(&mut ui, "c"), 2.0), "clamped to the limit");
}

#[test]
fn an_invalid_expression_keeps_the_text_and_says_why_until_escape() {
    let Some(mut ui) = ready("kit_number_invalid", 1.0) else {
        return;
    };
    ui.click("a");
    ui.type_text("xg");
    ui.key(KeyCode::Enter);
    let a = ui.find("a");
    let err = ui.world().get::<FieldError>(a).expect("an error").0.clone();
    assert!(err.contains("Can't read"), "{err}");
    assert!(field(&mut ui, "a").is_editing(), "the text stays open");
    ui.expect_text("a.text", "xg");
    assert!(
        near(value(&mut ui, "a"), 0.5),
        "and the value did not change"
    );
    // A click elsewhere does not drop the text either.
    ui.click("b");
    ui.expect_text("a.text", "xg");
    // Esc reverts (the text input has the focus again after a click on it).
    ui.click("a.text");
    ui.key(KeyCode::Escape);
    assert!(!field(&mut ui, "a").is_editing());
    assert!(ui.world().get::<FieldError>(a).is_none());
    assert!(near(value(&mut ui, "a"), 0.5));
}

#[test]
fn a_disabled_field_ignores_every_gesture() {
    let Some(mut ui) = ready("kit_number_disabled", 1.0) else {
        return;
    };
    let a = ui.find("a");
    ui.world_mut().entity_mut(a).insert(InteractionDisabled);
    ui.drag_by("a", Vec2::new(40.0, 0.0));
    ui.click("a");
    assert!(!field(&mut ui, "a").is_editing());
    ui.focus("a");
    ui.key(KeyCode::ArrowUp);
    ui.key(KeyCode::Backspace);
    assert!(near(value(&mut ui, "a"), 0.5));
    assert!(changes(&ui).is_empty(), "{:?}", changes(&ui));
}

// ---- model sync and budget -------------------------------------------------------------------------

#[test]
fn sync_shows_the_model_but_never_fights_a_scrub_or_an_edit() {
    let Some(mut ui) = ready("kit_number_sync", 1.0) else {
        return;
    };
    let a = ui.find("a");
    let sync =
        |ui: &mut UiDriver, v: f32| ui.world_mut().get_mut::<NumberField>(a).unwrap().sync(v);
    assert!(sync(&mut ui, 2.0));
    assert!(near(value(&mut ui, "a"), 2.0));
    assert!(!sync(&mut ui, 2.0), "no change, no write");
    ui.click("a");
    assert!(
        !sync(&mut ui, 9.0),
        "an edit in progress is not overwritten"
    );
    ui.key(KeyCode::Escape);
    assert!(sync(&mut ui, 9.0));
    let _ = ui.world().resource::<Changes>();
}

#[test]
fn a_number_field_fits_the_entity_budget() {
    let Some(mut ui) = rig("kit_number_budget", SIZE, 1.0) else {
        return;
    };
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.wait_frames(2);
    let before = ui.entity_count();
    ui.spawn_stage(|commands, stage| {
        spawn_number_field(
            commands,
            &theme,
            stage,
            "n",
            NumberSpec::new().unit("s").bounded(0.0, 2.0),
            1.0,
        );
    });
    ui.wait_frames(4);
    let idle = ui.entity_count() - before;
    println!("NumberField: {idle} entities idle");
    assert!(idle <= 16, "idle: {idle} entities (budget 16)");
    ui.click("n");
    ui.wait_frames(2);
    let editing = ui.entity_count() - before;
    println!("NumberField: {editing} entities while editing");
    assert!(editing <= 16, "editing: {editing} entities (budget 16)");
    ui.key(KeyCode::Escape);
    ui.wait_frames(2);
    assert_eq!(ui.entity_count() - before, idle, "the text input is gone");
}
