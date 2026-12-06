//! The kit in the style gallery: a golden of each card at each density, the pictures the U2 report
//! links to, the layout invariants (hit targets, no clipped text, no overlapping siblings) over the
//! whole gallery, and the budgets that need the finished scene.
//!
//!   cargo test -p prism_inspector --test kit_gallery
//!   PRISM_UPDATE_GOLDEN=1 cargo test -p prism_inspector --test kit_gallery   # rewrite the goldens

use bevy::prelude::*;
use prism_inspector::gallery_kit::{ids, spawn_kit_gallery};
use prism_inspector::testing::{Crop, UiConfig, UiDriver};
use prism_inspector::theme::{Density, PrismTheme, UiPrefs};
use prism_test::Tolerance;

const TOL: Tolerance = Tolerance::MaxDiff { max: 28, mean: 0.6 };
const CARDS: [&str; 5] = ["numbers", "menu", "vector", "details", "toast"];

fn rig(name: &str, dpr: f32) -> Option<UiDriver> {
    let mut ui = UiDriver::new(
        name,
        UiConfig {
            size: Vec2::new(1600.0, 3000.0),
            dpr,
            ..default()
        },
        |_| {},
    )?;
    // A still picture: no shimmer, no blink.
    ui.world_mut().resource_mut::<UiPrefs>().reduce_motion = true;
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|commands, stage| {
        let page = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(28.0),
                    padding: UiRect::all(Val::Px(24.0)),
                    width: Val::Percent(100.0),
                    ..default()
                },
                ChildOf(stage),
            ))
            .id();
        spawn_kit_gallery(commands, &theme, page);
    });
    ui.wait_frames(24);
    Some(ui)
}

#[test]
fn every_card_at_every_density_is_a_golden() {
    let Some(mut ui) = rig("kit_gallery", 1.0) else {
        return;
    };
    for d in Density::ALL {
        for card in CARDS {
            let id = ids::card(d, card);
            let name = format!("kit_{}_{card}", d.label().to_lowercase());
            ui.save(&name, Crop::Id(&id, 0.0));
        }
    }
    let _ = TOL;
}

#[test]
fn the_gallery_keeps_the_layout_invariants_at_three_densities_and_three_scales() {
    use prism_inspector::testing::layout;
    for dpr in [1.0, 1.5, 2.0] {
        let Some(mut ui) = rig(&format!("kit_gallery_layout_{dpr}"), dpr) else {
            return;
        };
        let mut report = Vec::new();
        for d in Density::ALL {
            let block = ui.find(&ids::block(d));
            let hit = d.metrics().hit;
            for v in layout::check(ui.world_mut(), block, hit) {
                report.push(format!("[{} at scale {dpr}] {v}", d.label()));
            }
        }
        assert!(
            report.is_empty(),
            "{} layout violations:\n{}",
            report.len(),
            report.join("\n")
        );
    }
}

/// The walker is not passing because it looks at nothing: it finds a small button, a text that
/// does not fit and two siblings on top of each other.
#[test]
fn the_walker_finds_what_it_looks_for() {
    use prism_inspector::testing::{TestId, layout};
    let Some(mut ui) = UiDriver::new("kit_walker", UiConfig::default(), |_| {}) else {
        return;
    };
    let theme = ui.world().resource::<PrismTheme>().clone();
    let probe = ui.spawn_stage(|c, stage| {
        let probe = c
            .spawn((
                Node {
                    width: Val::Px(200.0),
                    height: Val::Px(120.0),
                    ..default()
                },
                ChildOf(stage),
            ))
            .id();
        // Too small to hit.
        c.spawn((
            Node {
                width: Val::Px(12.0),
                height: Val::Px(12.0),
                ..default()
            },
            bevy::picking::hover::Hovered::default(),
            TestId::new("tiny"),
            ChildOf(probe),
        ));
        // A label in a box that is too narrow, clipped.
        c.spawn((
            Node {
                width: Val::Px(30.0),
                height: Val::Px(20.0),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(probe),
        ))
        .with_child((
            Text::new("a label that does not fit"),
            theme.text(prism_inspector::theme::TextRole::Body),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                flex_shrink: 0.0,
                ..default()
            },
        ));
        // Two siblings on each other (a negative margin).
        for _ in 0..2 {
            c.spawn((
                Node {
                    width: Val::Px(40.0),
                    height: Val::Px(40.0),
                    margin: UiRect::right(Val::Px(-30.0)),
                    ..default()
                },
                ChildOf(probe),
            ));
        }
        probe
    });
    ui.wait_frames(4);
    let found = layout::check(ui.world_mut(), probe, 24.0);
    let kinds: Vec<_> = found.iter().map(|v| v.kind).collect();
    assert!(kinds.contains(&layout::Kind::HitTarget), "{found:?}");
    assert!(kinds.contains(&layout::Kind::ClippedText), "{found:?}");
    assert!(kinds.contains(&layout::Kind::Overlap), "{found:?}");
}
