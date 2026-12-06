//! The fields other than `NumberField`: `ToggleField`, `VectorField`, `EnumField`, `ColorField`,
//! `SearchField` and `Chip`. Each answers the rows of §6.4 that apply to it, by pointer and by
//! keyboard: choose, reset, copy and paste, and the keys of its own kind.
//!
//!   cargo test -p prism_inspector --test kit_fields

mod common;

use bevy::prelude::*;
use common::{Bools, Colors, Indices, Searches, Vecs, clear, near, rig};
use prism_inspector::testing::UiDriver;
use prism_inspector::theme::{Pillar, PrismTheme};
use prism_inspector::widgets::ColorChange;
use prism_inspector::widgets::kit::{
    ColorField, EnumField, EnumSpec, NumberField, NumberSpec, SearchField, ToggleField,
    VectorField, spawn_chip_button, spawn_color_field, spawn_enum_field, spawn_search_field,
    spawn_toggle_field, spawn_vector_field,
};

const SIZE: Vec2 = Vec2::new(520.0, 420.0);

fn ready(name: &str, dpr: f32) -> Option<UiDriver> {
    let mut ui = rig(name, SIZE, dpr)?;
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        let col = c
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    padding: UiRect::all(Val::Px(12.0)),
                    width: Val::Px(480.0),
                    ..default()
                },
                ChildOf(stage),
            ))
            .id();
        spawn_toggle_field(c, &theme, col, "t", true, Some(false), Pillar::Materials);
        spawn_vector_field(
            c,
            &theme,
            col,
            "v",
            3,
            NumberSpec::new().step(0.1),
            Vec4::new(1.0, 2.0, 3.0, 0.0),
            Some(Vec4::ZERO),
            false,
        );
        spawn_enum_field(
            c,
            &theme,
            col,
            "seg",
            EnumSpec::new(["Back", "Front", "None"]).default_index(0),
            0,
        );
        spawn_enum_field(
            c,
            &theme,
            col,
            "dd",
            EnumSpec::new(["Auto", "Forward", "Deferred", "Forward+", "Visibility"]),
            0,
        );
        spawn_color_field(
            c,
            &theme,
            col,
            "col",
            LinearRgba::new(0.5, 0.25, 0.125, 1.0),
            Some(LinearRgba::WHITE),
        );
        spawn_color_field(
            c,
            &theme,
            col,
            "col2",
            LinearRgba::new(1.0, 0.0, 0.0, 1.0),
            None,
        );
        spawn_search_field(c, &theme, col, "s", "Search");
        let chips = c
            .spawn((
                Node {
                    column_gap: Val::Px(6.0),
                    ..default()
                },
                ChildOf(col),
            ))
            .id();
        spawn_chip_button(c, &theme, chips, "chip", "Modified", None, false);
    });
    ui.wait_frames(8);
    Some(ui)
}

fn toggle(ui: &mut UiDriver, id: &str) -> bool {
    let e = ui.find(id);
    ui.world().get::<ToggleField>(e).unwrap().value
}

// ---- toggle -------------------------------------------------------------------------------------

#[test]
fn a_toggle_flips_by_click_space_and_enter_and_resets_copies_and_pastes() {
    let Some(mut ui) = ready("kit_toggle", 1.0) else {
        return;
    };
    assert!(toggle(&mut ui, "t"));
    ui.click("t");
    assert!(!toggle(&mut ui, "t"), "click");
    ui.focus("t");
    ui.key(KeyCode::Space);
    assert!(toggle(&mut ui, "t"), "Space");
    ui.key(KeyCode::Enter);
    assert!(!toggle(&mut ui, "t"), "Enter");
    assert_eq!(ui.world().resource::<Bools>().0.len(), 3);
    // Reset: the default is `false`; flip it on, then Backspace by hover and by focus.
    ui.click("t");
    ui.hover("t");
    ui.key(KeyCode::Backspace);
    assert!(!toggle(&mut ui, "t"), "reset by hover");
    ui.key(KeyCode::Space);
    ui.key(KeyCode::Delete);
    assert!(!toggle(&mut ui, "t"), "reset by focus");
    // Copy and paste.
    ui.key(KeyCode::Space);
    ui.key_with(KeyCode::KeyC, &[KeyCode::SuperLeft]);
    ui.key(KeyCode::Backspace);
    assert!(!toggle(&mut ui, "t"));
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    assert!(toggle(&mut ui, "t"), "pasted `true`");
}

// ---- vector -------------------------------------------------------------------------------------

fn vec_value(ui: &mut UiDriver) -> Vec4 {
    let e = ui.find("v");
    ui.world().get::<VectorField>(e).unwrap().value
}

#[test]
fn a_vector_scrubs_a_component_links_copies_the_whole_and_resets() {
    let Some(mut ui) = ready("kit_vector", 1.0) else {
        return;
    };
    // A drag on X: step 0.1, 4 px each.
    ui.drag_by("v.x", Vec2::new(20.0, 0.0));
    assert!(near(vec_value(&mut ui).x, 1.5));
    assert!(near(vec_value(&mut ui).y, 2.0), "the others stay");
    assert!(
        ui.world().resource::<Vecs>().0.last().unwrap().2,
        "ends with a final change"
    );
    // The link: by pointer and by keyboard; linked, one scrub moves all three.
    ui.click("v.link");
    ui.drag_by("v.y", Vec2::new(40.0, 0.0));
    let v = vec_value(&mut ui);
    assert!(near(v.x, 2.5) && near(v.y, 3.0) && near(v.z, 4.0), "{v:?}");
    ui.focus("v.link");
    ui.key(KeyCode::Space);
    ui.drag_by("v.z", Vec2::new(-20.0, 0.0));
    let v2 = vec_value(&mut ui);
    assert!(near(v2.x, v.x) && near(v2.z, 3.5), "unlinked again: {v2:?}");
    // Copy the whole vector (Cmd+Alt+C), reset a component, paste the whole.
    ui.hover("v.x");
    ui.key_with(KeyCode::KeyC, &[KeyCode::SuperLeft, KeyCode::AltLeft]);
    ui.key(KeyCode::Backspace);
    assert!(
        near(vec_value(&mut ui).x, 0.0),
        "Backspace resets the component under the pointer"
    );
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft, KeyCode::AltLeft]);
    assert!(near(vec_value(&mut ui).x, v2.x) && near(vec_value(&mut ui).z, 3.5));
    // The whole vector resets through the event the row's arrow sends.
    let e = ui.find("v");
    ui.world_mut()
        .trigger(prism_inspector::widgets::kit::ResetValue { entity: e });
    ui.wait_frames(2);
    assert_eq!(vec_value(&mut ui), Vec4::ZERO);
    // The components show the vector.
    let x = ui.find("v.x");
    assert!(near(ui.world().get::<NumberField>(x).unwrap().value, 0.0));
}

#[test]
fn a_vector_takes_a_tuple_or_a_hex_color_by_paste_and_the_model_by_sync() {
    use prism_inspector::widgets::kit::KitClipboard;
    let Some(mut ui) = ready("kit_vector_paste", 1.0) else {
        return;
    };
    ui.world_mut().resource_mut::<KitClipboard>().buffer = "(0.5, 1.5, 2.5)".into();
    ui.focus("v.y");
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    let v = vec_value(&mut ui);
    assert!(near(v.x, 0.5) && near(v.y, 1.5) && near(v.z, 2.5), "{v:?}");
    ui.world_mut().resource_mut::<KitClipboard>().buffer = "#FF8800".into();
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    let v = vec_value(&mut ui);
    assert!(
        near(v.x, 1.0) && v.y > 0.2 && v.y < 0.3 && near(v.z, 0.0),
        "linear: {v:?}"
    );
    ui.wait_frames(2);
    // The model changes under the widget.
    let e = ui.find("v");
    assert!(
        ui.world_mut()
            .get_mut::<VectorField>(e)
            .unwrap()
            .sync(Vec4::new(9.0, 8.0, 7.0, 0.0))
    );
    ui.wait_frames(3);
    let x = ui.find("v.x");
    assert!(near(ui.world().get::<NumberField>(x).unwrap().value, 9.0));
    let _ = clear;
}

// ---- enum -----------------------------------------------------------------------------------------

fn selected(ui: &mut UiDriver, id: &str) -> usize {
    let e = ui.find(id);
    ui.world().get::<EnumField>(e).unwrap().selected
}

#[test]
fn a_segmented_enum_by_click_and_keys_with_reset_copy_and_paste() {
    let Some(mut ui) = ready("kit_enum_seg", 1.0) else {
        return;
    };
    let seg = ui.find("seg");
    assert!(ui.world().get::<EnumField>(seg).unwrap().is_segmented());
    ui.click("seg.1");
    assert_eq!(selected(&mut ui, "seg"), 1);
    ui.focus("seg");
    ui.key(KeyCode::ArrowRight);
    assert_eq!(selected(&mut ui, "seg"), 2);
    ui.key(KeyCode::ArrowRight);
    assert_eq!(selected(&mut ui, "seg"), 2, "stops at the end");
    ui.key(KeyCode::Home);
    assert_eq!(selected(&mut ui, "seg"), 0);
    ui.key(KeyCode::End);
    assert_eq!(selected(&mut ui, "seg"), 2);
    ui.key(KeyCode::ArrowUp);
    assert_eq!(selected(&mut ui, "seg"), 1);
    // Reset (default 0), then copy and paste the option's text.
    ui.key(KeyCode::Backspace);
    assert_eq!(selected(&mut ui, "seg"), 0);
    ui.click("seg.2");
    ui.hover("seg");
    ui.key_with(KeyCode::KeyC, &[KeyCode::SuperLeft]);
    ui.key(KeyCode::Backspace);
    assert_eq!(selected(&mut ui, "seg"), 0, "reset by hover");
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    assert_eq!(selected(&mut ui, "seg"), 2, "pasted `None`");
    assert_eq!(
        ui.world().resource::<Indices>().0.last().map(|c| c.1),
        Some(2)
    );
}

#[test]
fn a_dropdown_enum_opens_a_menu_by_click_or_key_and_chooses() {
    use prism_inspector::widgets::kit::menu;
    let Some(mut ui) = ready("kit_enum_dd", 1.0) else {
        return;
    };
    let dd = ui.find("dd");
    assert!(!ui.world().get::<EnumField>(dd).unwrap().is_segmented());
    ui.click("dd");
    ui.wait_frames(2);
    assert!(menu::is_open(ui.world_mut()));
    // The menu is as wide as the field and under it.
    let field = ui.rect("dd");
    let list = ui.rect("menu");
    assert!(
        list.min.y >= field.max.y - 1.0 && (list.min.x - field.min.x).abs() <= 2.0,
        "{list:?} under {field:?}"
    );
    ui.click("menu.opt.2");
    assert_eq!(selected(&mut ui, "dd"), 2);
    ui.wait_frames(2);
    assert!(!menu::is_open(ui.world_mut()));
    // By keyboard: Enter opens, Down moves, Enter chooses (the pointer is out of the way: a row
    // under it would be highlighted).
    ui.move_to(Vec2::new(510.0, 410.0));
    ui.focus("dd");
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    assert!(menu::is_open(ui.world_mut()));
    ui.key(KeyCode::ArrowDown);
    ui.key(KeyCode::ArrowDown);
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    assert_eq!(selected(&mut ui, "dd"), 1);
    assert!(ui.text("dd").starts_with("Forward"), "{}", ui.text("dd"));
}

#[test]
fn a_long_enum_has_a_search_field_that_filters_the_list() {
    use prism_inspector::widgets::kit::menu;
    let Some(mut ui) = rig("kit_enum_search", SIZE, 1.0) else {
        return;
    };
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        spawn_enum_field(
            c,
            &theme,
            stage,
            "long",
            EnumSpec::new((0..12).map(|i| format!("Option {i}"))),
            0,
        );
    });
    ui.wait_frames(4);
    ui.click("long");
    ui.wait_frames(3);
    // The search field has the focus: type.
    ui.type_text("11");
    ui.wait_frames(3);
    let _ = ui.find("menu.opt.11");
    let row3 = ui.find("menu.opt.3");
    let hidden = ui.world().get::<Node>(row3).unwrap().display;
    assert_eq!(hidden, Display::None, "non-matching entries are hidden");
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    assert_eq!(selected(&mut ui, "long"), 11, "Enter picks the first match");
    assert!(!menu::is_open(ui.world_mut()));
}

// ---- color ----------------------------------------------------------------------------------------

fn color(ui: &mut UiDriver, id: &str) -> LinearRgba {
    let e = ui.find(id);
    ui.world().get::<ColorField>(e).unwrap().value
}

#[test]
fn a_color_edits_its_hex_and_opens_the_linear_numbers() {
    let Some(mut ui) = ready("kit_color_hex", 1.0) else {
        return;
    };
    ui.click("col.hex");
    let hex = ui.text("col.hex.text");
    assert!(hex.starts_with('#') && hex.len() == 7, "{hex}");
    ui.type_text("#FF8800");
    ui.key(KeyCode::Enter);
    let c = color(&mut ui, "col");
    assert!(
        c.red > 0.99 && c.green > 0.2 && c.green < 0.3 && c.blue < 0.01,
        "{c:?}"
    );
    assert!(ui.world().resource::<Colors>().0.last().unwrap().2);
    // An invalid hex keeps the text, with the error; Esc restores.
    ui.click("col.hex");
    ui.type_text("zz");
    ui.key(KeyCode::Enter);
    let e = ui.find("col");
    assert!(
        ui.world()
            .get::<prism_inspector::widgets::kit::FieldError>(e)
            .is_some()
    );
    ui.key(KeyCode::Escape);
    assert!(
        ui.world()
            .get::<prism_inspector::widgets::kit::FieldError>(e)
            .is_none()
    );
    assert!(color(&mut ui, "col").red > 0.99);
    // The linear numbers spawn when the chip is on and despawn when it is off.
    assert!(
        ui.world()
            .get::<ColorField>(e)
            .unwrap()
            .channel(0)
            .is_none()
    );
    ui.click("col.linear");
    ui.wait_frames(3);
    assert!(
        ui.world()
            .get::<ColorField>(e)
            .unwrap()
            .channel(0)
            .is_some()
    );
    ui.drag_by_with("col.r", Vec2::new(40.0, 0.0), &[KeyCode::AltLeft]);
    let c2 = color(&mut ui, "col");
    assert!(
        c2.red > 1.2,
        "an HDR value is typed or scrubbed in the linear row: {c2:?}"
    );
    ui.expect_text("col.hex", &format!("{:.2} · HDR", c2.red));
    ui.click("col.linear");
    ui.wait_frames(3);
    assert!(
        ui.world()
            .get::<ColorField>(e)
            .unwrap()
            .channel(0)
            .is_none()
    );
}

#[test]
fn a_color_resets_copies_pastes_and_takes_a_drop() {
    let Some(mut ui) = ready("kit_color_misc", 1.0) else {
        return;
    };
    // Copy, reset (default white), paste.
    ui.hover("col.hex");
    ui.key_with(KeyCode::KeyC, &[KeyCode::SuperLeft]);
    ui.key(KeyCode::Backspace);
    assert!(near(color(&mut ui, "col").red, 1.0), "reset to the default");
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    let c = color(&mut ui, "col");
    assert!(c.red > 0.45 && c.red < 0.55, "pasted: {c:?}");
    // A drag from one hex label onto another field copies the color.
    let (from, to) = (ui.rect("col2.hex").center(), ui.rect("col.hex").center());
    ui.drag(from, to);
    ui.wait_frames(2);
    let dropped = color(&mut ui, "col");
    assert!(
        dropped.red > 0.99 && dropped.green < 0.01,
        "dropped a red: {dropped:?}"
    );
    // The eyedropper asks for a sample.
    #[derive(Resource, Default)]
    struct Asked(u32);
    ui.world_mut().init_resource::<Asked>();
    ui.world_mut().add_observer(
        |_: On<prism_inspector::widgets::kit::EyedropperRequested>, mut a: ResMut<Asked>| a.0 += 1,
    );
    ui.click("col.eyedropper");
    ui.focus("col.eyedropper");
    ui.key(KeyCode::Enter);
    assert_eq!(ui.world().resource::<Asked>().0, 2);
    let _ = ColorChange {
        entity: Entity::PLACEHOLDER,
        value: LinearRgba::BLACK,
        is_final: true,
    };
}

// ---- search ---------------------------------------------------------------------------------------

#[test]
fn a_search_field_reports_text_clears_with_escape_then_blurs() {
    let Some(mut ui) = ready("kit_search", 1.0) else {
        return;
    };
    ui.click("s.box");
    ui.type_text("rough");
    ui.wait_frames(2);
    assert_eq!(
        ui.world()
            .resource::<Searches>()
            .0
            .last()
            .map(|s| s.1.as_str()),
        Some("rough")
    );
    // Esc clears and keeps the focus; a second Esc blurs.
    ui.key(KeyCode::Escape);
    ui.wait_frames(2);
    assert_eq!(
        ui.world()
            .resource::<Searches>()
            .0
            .last()
            .map(|s| s.1.as_str()),
        Some("")
    );
    let input = ui.find("s");
    assert_eq!(
        ui.world().resource::<bevy::input_focus::InputFocus>().get(),
        Some(input),
        "still focused"
    );
    ui.key(KeyCode::Escape);
    assert_eq!(
        ui.world().resource::<bevy::input_focus::InputFocus>().get(),
        None,
        "blurred"
    );
    // The clear button.
    ui.click("s");
    ui.type_text("xyz");
    ui.wait_frames(2);
    ui.key(KeyCode::Tab);
    ui.wait_frames(2);
    ui.click("s.clear");
    ui.wait_frames(2);
    assert_eq!(
        ui.world()
            .resource::<Searches>()
            .0
            .last()
            .map(|s| s.1.as_str()),
        Some("")
    );
    let sbox = ui.find("s.box");
    let field = ui
        .world()
        .get::<SearchField>(sbox)
        .unwrap()
        .text()
        .to_string();
    assert_eq!(field, "");
}

// ---- chip -----------------------------------------------------------------------------------------

#[test]
fn a_chip_button_toggles_by_click_and_by_keyboard() {
    let Some(mut ui) = ready("kit_chip", 1.0) else {
        return;
    };
    ui.click("chip");
    assert_eq!(
        ui.world().resource::<Bools>().0.last().map(|c| c.1),
        Some(true)
    );
    ui.focus("chip");
    ui.key(KeyCode::Space);
    assert_eq!(
        ui.world().resource::<Bools>().0.last().map(|c| c.1),
        Some(false)
    );
    ui.key(KeyCode::Enter);
    assert_eq!(
        ui.world().resource::<Bools>().0.last().map(|c| c.1),
        Some(true)
    );
}
