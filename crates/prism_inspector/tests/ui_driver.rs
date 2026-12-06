//! Spike (f) of U0 (`docs/spikes/ux.md`): the `UiDriver` harness and a screenshot golden. A tiny
//! UI (a counter button, a text field, a drag handle, a scroll counter) is driven with synthetic
//! pointer and keyboard messages and addressed by `TestId`, at two display scales; a crop of it is
//! compared with a golden through `MaxDiff`.
//!
//!   cargo test -p prism_inspector --test ui_driver
//!   PRISM_UPDATE_GOLDEN=1 cargo test -p prism_inspector --test ui_driver    # rewrite the goldens

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::events::{PointerClick, PointerDrag, PointerScroll};
use bevy::prelude::*;
use bevy::ui_widgets::TextInput;
use prism_inspector::fonts::{Icon, UiFonts, UiFontsPlugin};
use prism_inspector::testing::{Crop, TestId, UiConfig, UiDriver};
use prism_inspector::theme::token;
use prism_test::Tolerance;

/// A theme token's color (the fixtures use no color literal: `tests/theme_rules.rs`).
fn tok(t: bevy::feathers::theme::ThemeToken) -> Color {
    prism_inspector::theme::default_color(t)
}

#[derive(Component)]
struct Counter(i32);

/// The golden's tolerance: text antialiasing may differ in the last bit between runs.
const TOL: Tolerance = Tolerance::MaxDiff {
    max: 12,
    mean: 0.15,
};

fn build(ui: &mut UiDriver) {
    let fonts = ui.world().resource::<UiFonts>().clone();
    ui.spawn_stage(|commands, stage| {
        commands.entity(stage).with_children(|p| {
            p.spawn((
                Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(8.0),
                    padding: UiRect::all(Val::Px(12.0)),
                    align_items: AlignItems::Center,
                    ..default()
                },
                TestId::new("toolbar"),
            ))
            .with_children(|row| {
                // A counter button: a click adds one.
                row.spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(tok(token::SURFACE_HIGH)),
                    BorderColor::all(tok(token::BORDER_DEFAULT)),
                    Counter(0),
                    TestId::new("inc"),
                ))
                .observe(
                    |click: On<PointerClick>,
                     mut counters: Query<(&mut Counter, &Children)>,
                     mut texts: Query<&mut Text>| {
                        if let Ok((mut c, children)) = counters.get_mut(click.entity) {
                            c.0 += 1;
                            for child in children.iter() {
                                if let Ok(mut t) = texts.get_mut(child) {
                                    t.0 = format!("clicked {}", c.0);
                                }
                            }
                        }
                    },
                )
                .with_children(|b| {
                    b.spawn((
                        Text::new("clicked 0"),
                        fonts.sans(13.0, 500),
                        TextColor(tok(token::TEXT_PRIMARY)),
                        Pickable::IGNORE,
                    ));
                });
                // The icon font next to it.
                row.spawn((
                    Text::new(format!(
                        "{}{}{}",
                        Icon::Save.glyph(),
                        Icon::Undo.glyph(),
                        Icon::Eye.glyph()
                    )),
                    fonts.icon(16.0),
                    TextColor(tok(token::ACCENT_GRAPH)),
                ));
            });
            // A single-line text field.
            p.spawn((
                Node {
                    width: Val::Px(220.0),
                    margin: UiRect::axes(Val::Px(12.0), Val::Px(4.0)),
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..default()
                },
                BackgroundColor(tok(token::SURFACE_HIGH)),
                BorderColor::all(tok(token::BORDER_DEFAULT)),
                TextInput,
                // Without a `TabIndex` a press does not focus the field (`PointerFocusPlugin`).
                TabIndex(0),
                bevy::text::EditableText::new("rock"),
                fonts.mono(13.0, 400),
                TextColor(tok(token::TEXT_PRIMARY)),
                TestId::new("name"),
            ));
            // A handle that remembers how far it was dragged, and a counter of wheel notches.
            p.spawn((
                Node {
                    width: Val::Px(120.0),
                    height: Val::Px(28.0),
                    margin: UiRect::axes(Val::Px(12.0), Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(tok(token::ACCENT_GRAPH)),
                Text::new("0"),
                fonts.mono(12.0, 500),
                TextColor(Color::BLACK),
                TestId::new("handle"),
            ))
            .observe(|drag: On<PointerDrag>, mut texts: Query<&mut Text>| {
                if let Ok(mut t) = texts.get_mut(drag.entity) {
                    t.0 = format!("{:.0}", drag.distance.x);
                }
            })
            .observe(|scroll: On<PointerScroll>, mut texts: Query<&mut Text>| {
                if let Ok(mut t) = texts.get_mut(scroll.entity) {
                    t.0 = format!("wheel {:+.0}", scroll.y);
                }
            });
        });
    });
}

fn rig(name: &str, dpr: f32) -> Option<UiDriver> {
    let mut ui = UiDriver::new(name, UiConfig { dpr, ..default() }, |app| {
        app.add_plugins(UiFontsPlugin);
    })?;
    build(&mut ui);
    ui.wait_frames(8);
    Some(ui)
}

#[test]
fn click_type_drag_and_wheel_by_test_id_at_two_display_scales() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = rig(&format!("ui_driver_dpr{dpr}"), dpr) else {
            return;
        };
        // The box of a control is reported in logical UI px whatever the display scale.
        let toolbar = ui.rect("toolbar");
        assert!(
            (toolbar.min - Vec2::ZERO).abs().max_element() < 1.0,
            "dpr {dpr}: toolbar at the stage's origin, got {toolbar:?}"
        );
        // Click: the button counts, twice.
        ui.expect_text("inc", "clicked 0");
        ui.click("inc");
        ui.expect_text("inc", "clicked 1");
        ui.click("inc");
        ui.expect_text("inc", "clicked 2");
        // Type: click the field, select all, replace.
        ui.click("name");
        ui.expect_text("name", "rock");
        ui.key_with(KeyCode::KeyA, &[KeyCode::SuperLeft]);
        ui.type_text("mossy 42");
        ui.expect_text("name", "mossy 42");
        // Drag: `PointerDrag::distance` is in the target's logical px, that is UI px times `UiScale`.
        ui.drag_by("handle", Vec2::new(30.0, 0.0));
        let dragged: f32 = ui.text("handle").parse().expect("a number");
        assert!(
            (dragged - 30.0 * dpr).abs() <= 1.0,
            "dpr {dpr}: drag distance {dragged}"
        );
        // Wheel.
        ui.wheel("handle", 3.0);
        ui.expect_text("handle", "wheel +3");
    }
}

#[test]
fn a_crop_golden_at_dpr_1_and_2() {
    for dpr in [1.0, 2.0] {
        let Some(mut ui) = rig(&format!("ui_driver_golden{dpr}"), dpr) else {
            return;
        };
        ui.click("inc");
        ui.golden(
            &format!("driver_toolbar_dpr{dpr}"),
            Crop::Id("toolbar", 4.0),
            TOL,
        );
    }
}
