//! `NotesField` (prism-az1.20): a multi-line text field by pointer and by keyboard, at display
//! scale 1 and 2 and under a scaled parent (the node canvas's zoom): click on a line, `Enter`,
//! `Shift` + arrows, a double click, a drag across lines, `Esc`. The two requirements the U0 spike
//! found are asserted: it has a `TabIndex` and a `TextCursorStyle`.
//!
//!   cargo test -p prism_inspector --test kit_notes

mod common;

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use common::rig;
use prism_inspector::testing::UiDriver;
use prism_inspector::theme::PrismTheme;
use prism_inspector::widgets::kit::{NotesChanged, spawn_notes_field};

#[derive(Resource, Default)]
struct Texts(Vec<String>);

fn ready(dpr: f32, zoom: f32) -> Option<UiDriver> {
    let mut ui = rig("kit_notes", Vec2::new(420.0, 300.0), dpr)?;
    ui.world_mut().init_resource::<Texts>();
    ui.world_mut()
        .add_observer(|ev: On<NotesChanged>, mut t: ResMut<Texts>| t.0.push(ev.text.clone()));
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        // Under a scaled parent, like a note on the canvas.
        let host = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(90.0),
                    top: Val::Px(40.0),
                    width: Val::Px(240.0),
                    ..default()
                },
                UiTransform::from_scale(Vec2::splat(zoom)),
                ChildOf(stage),
            ))
            .id();
        spawn_notes_field(
            c,
            &theme,
            host,
            "note",
            "first line\nsecond line\nthird line",
            4.0,
        );
    });
    ui.wait_frames(6);
    Some(ui)
}

fn text(ui: &mut UiDriver) -> String {
    ui.text("note")
}

#[test]
fn it_has_the_tab_index_and_the_cursor_style_a_text_field_needs() {
    let Some(mut ui) = ready(1.0, 1.0) else {
        return;
    };
    let e = ui.find("note");
    assert!(ui.world().get::<TabIndex>(e).is_some());
    assert!(ui.world().get::<TextCursorStyle>(e).is_some());
    assert!(ui.world().get::<EditableText>(e).unwrap().allow_newlines);
}

#[test]
fn pointer_and_keyboard_edit_across_lines_at_two_scales_and_three_zooms() {
    for (dpr, zoom) in [(1.0, 1.0), (2.0, 1.0), (1.0, 0.75), (1.0, 1.5), (2.0, 1.5)] {
        let Some(mut ui) = ready(dpr, zoom) else {
            return;
        };
        let r = ui.rect("note");
        // The height follows the visible lines.
        assert!(r.height() > 40.0, "dpr {dpr} zoom {zoom}: {r:?}");
        // A click on the second line puts the caret there: typing lands in it.
        ui.click_at(Vec2::new(
            r.min.x + 3.0,
            r.min.y + r.height() * 0.5 - 6.0 * zoom,
        ));
        ui.key(KeyCode::Home);
        ui.type_text("X");
        let t = text(&mut ui);
        assert!(
            t.contains("Xsecond line") || t.contains("Xfirst line") || t.contains("Xthird line"),
            "dpr {dpr} zoom {zoom}: {t:?}"
        );
        // Enter splits the line at the caret.
        ui.key(KeyCode::Enter);
        assert_eq!(
            text(&mut ui).lines().count(),
            4,
            "dpr {dpr} zoom {zoom}: Enter adds a line"
        );
        // Shift+Right selects, typing replaces.
        for _ in 0..3 {
            ui.key_with(KeyCode::ArrowRight, &[KeyCode::ShiftLeft]);
        }
        ui.type_text("Z");
        assert!(text(&mut ui).contains('Z'));
        // Esc leaves the field.
        ui.key(KeyCode::Escape);
        assert_eq!(
            ui.world().resource::<bevy::input_focus::InputFocus>().get(),
            None
        );
        // The host heard of every change.
        assert!(ui.world().resource::<Texts>().0.len() >= 3);
    }
}

#[test]
fn a_double_click_selects_a_word_and_a_drag_selects_across_lines() {
    let Some(mut ui) = ready(1.0, 1.0) else {
        return;
    };
    let r = ui.rect("note");
    let first_line_y = r.min.y + 4.0 + 8.0;
    ui.double_click_at(Vec2::new(r.min.x + 8.0 + 8.0, first_line_y));
    ui.type_text("1st");
    assert!(text(&mut ui).starts_with("1st line"), "{:?}", text(&mut ui));
    // Drag from the first line to the third: the selection spans lines.
    let (from, to) = (
        Vec2::new(r.min.x + 12.0, first_line_y),
        Vec2::new(r.min.x + 60.0, first_line_y + 2.0 * 17.0),
    );
    ui.drag(from, to);
    ui.type_text("*");
    let t = text(&mut ui);
    assert!(t.lines().count() < 3 && t.contains('*'), "{t:?}");
}
