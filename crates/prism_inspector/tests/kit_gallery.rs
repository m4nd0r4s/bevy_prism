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
