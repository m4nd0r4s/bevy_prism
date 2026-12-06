//! The `F9` UI debug overlay: hover a control and the card names its entity, `TestId`, size, hit
//! area and theme tokens; the outline follows the box; `F9` again removes every entity.
//!
//!   cargo test -p prism_inspector --test debug_ui

use bevy::feathers::theme::{ThemeBackgroundColor, ThemeTextColor};
use bevy::input::keyboard::KeyCode;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use prism_inspector::debug_ui::{UiDebug, UiDebugCard, UiDebugOutline, describe};
use prism_inspector::testing::{TestId, UiConfig, UiDriver};
use prism_inspector::theme::token;

fn rig() -> Option<UiDriver> {
    let mut ui = UiDriver::new("debug_ui", UiConfig::default(), |app| {
        app.add_plugins(prism_inspector::InspectorWidgetsPlugin);
        app.add_plugins(prism_inspector::debug_ui::UiDebugPlugin);
    })?;
    ui.spawn_stage(|commands, stage| {
        commands.entity(stage).with_children(|p| {
            p.spawn((
                Node {
                    width: Val::Px(120.0),
                    height: Val::Px(18.0),
                    margin: UiRect::all(Val::Px(20.0)),
                    ..default()
                },
                ThemeBackgroundColor(token::SURFACE_HIGH),
                TabIndex(0),
                Name::new("small control"),
                TestId::new("materials.rock.moss_amount"),
            ))
            .with_child((
                Text::new("x"),
                ThemeTextColor(token::TEXT_PRIMARY),
                Pickable::IGNORE,
            ));
        });
    });
    ui.wait_frames(3);
    Some(ui)
}

fn count<C: Component>(ui: &mut UiDriver) -> usize {
    let w = ui.world_mut();
    w.query_filtered::<(), With<C>>().iter(w).count()
}

fn card_text(ui: &mut UiDriver) -> String {
    let w = ui.world_mut();
    let card = w
        .query_filtered::<&Children, With<UiDebugCard>>()
        .single(w)
        .expect("the card")
        .iter()
        .next()
        .unwrap();
    w.get::<Text>(card).unwrap().0.clone()
}

#[test]
fn f9_shows_the_hovered_control_and_a_second_f9_removes_it() {
    let Some(mut ui) = rig() else { return };
    // Off: nothing exists.
    assert_eq!(count::<UiDebugCard>(&mut ui), 0);
    ui.key(KeyCode::F9);
    ui.wait_frames(2);
    assert!(ui.world().resource::<UiDebug>().enabled);
    ui.hover("materials.rock.moss_amount");
    ui.wait_frames(2);
    let text = card_text(&mut ui);
    for needle in [
        "small control",
        "materials.rock.moss_amount",
        "size  120.0 x 18.0 px",
        "hit   120.0 x 18.0 px  (minimum 24)  TOO SMALL",
        "bg    prism.surface.high",
    ] {
        assert!(text.contains(needle), "`{needle}` missing from:\n{text}");
    }
    // The outline is on the control's box.
    let r = ui.rect("materials.rock.moss_amount");
    let w = ui.world_mut();
    let outline = w
        .query_filtered::<&Node, With<UiDebugOutline>>()
        .single(w)
        .unwrap();
    assert_eq!(outline.display, Display::Flex);
    assert_eq!(outline.left, Val::Px(r.min.x));
    assert_eq!(outline.width, Val::Px(r.width()));
    // F9 again: the overlay is gone, not hidden.
    ui.key(KeyCode::F9);
    ui.wait_frames(2);
    assert!(!ui.world().resource::<UiDebug>().enabled);
    assert_eq!(count::<UiDebugCard>(&mut ui), 0);
    assert_eq!(count::<UiDebugOutline>(&mut ui), 0);
}

#[test]
fn the_card_lists_what_it_knows_and_nothing_else() {
    let lines = describe(
        Entity::from_raw_u32(7).unwrap(),
        None,
        None,
        Rect::new(10.0, 20.0, 110.0, 46.0),
        24.0,
        false,
        &[],
    );
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("(no Name)"));
    assert!(lines[1].contains("100.0 x 26.0"));
    // A control at least as big as the minimum is not flagged.
    let ok = describe(
        Entity::from_raw_u32(7).unwrap(),
        Some("a"),
        Some("id"),
        Rect::new(0.0, 0.0, 30.0, 24.0),
        24.0,
        true,
        &[("bg", "prism.x".into())],
    );
    assert!(
        ok.iter()
            .any(|l| l.contains("hit") && !l.contains("TOO SMALL"))
    );
    assert!(
        ok.iter()
            .any(|l| l.starts_with("bg") && l.ends_with("prism.x"))
    );
}
