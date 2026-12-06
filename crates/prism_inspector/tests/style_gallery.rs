//! The style gallery (`prism_inspector::gallery`, example `style_gallery`) rendered offscreen:
//! goldens of the three density modes (crops, a small `MaxDiff`), the layout each density asks
//! for, and the glyph-atlas policy (a bounded number of pages, cleared when the scale changes).
//!
//!   cargo test -p prism_inspector --test style_gallery
//!   PRISM_UPDATE_GOLDEN=1 cargo test -p prism_inspector --test style_gallery   # rewrite the goldens

use bevy::prelude::*;
use bevy::text::FontAtlasSet;
use prism_inspector::gallery::{ids, spawn_gallery};
use prism_inspector::testing::{Crop, UiConfig, UiDriver};
use prism_inspector::theme::{Density, PrismTheme, UiPrefs};
use prism_test::Tolerance;

/// Text antialiasing may differ in the last bit between runs: crops, and a small `MaxDiff`.
const TOL: Tolerance = Tolerance::MaxDiff { max: 24, mean: 0.5 };

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = UiDriver::new(
        name,
        UiConfig {
            size: Vec2::new(1180.0, 6000.0),
            ..default()
        },
        |_| {},
    )?;
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|commands, stage| {
        spawn_gallery(commands, &theme, stage);
    });
    ui.wait_frames(6);
    Some(ui)
}

#[test]
fn the_density_samples_are_goldens() {
    let Some(mut ui) = rig("style_gallery") else {
        return;
    };
    for d in Density::ALL {
        let id = ids::density(d);
        ui.golden(
            &format!("gallery_density_{}", d.label().to_lowercase()),
            Crop::Id(&id, 0.0),
            TOL,
        );
    }
    // The crops the report links to, and the other sections.
    for (name, id) in [
        ("gallery_colors", ids::COLORS),
        ("gallery_type", ids::TYPE),
        ("gallery_icons", ids::ICONS),
        ("gallery_elevation", ids::ELEVATION),
    ] {
        ui.save(name, Crop::Id(id, 8.0));
    }
    for d in Density::ALL {
        let id = ids::density(d);
        ui.save(
            &format!("gallery_density_{}", d.label().to_lowercase()),
            Crop::Id(&id, 0.0),
        );
    }
}

/// A denser mode makes a shorter sample, and a bigger hit target makes a taller one; the width
/// is the same (the geometry follows the metrics, not the text).
#[test]
fn each_density_sets_the_height_of_its_sample() {
    let Some(mut ui) = rig("style_gallery_layout") else {
        return;
    };
    let size = |ui: &mut UiDriver, d: Density| ui.rect(&ids::density(d)).size();
    let (compact, comfortable, spacious) = (
        size(&mut ui, Density::Compact),
        size(&mut ui, Density::Comfortable),
        size(&mut ui, Density::Spacious),
    );
    assert!(
        compact.y < comfortable.y && comfortable.y < spacious.y,
        "{compact} {comfortable} {spacious}"
    );
    assert_eq!(
        (compact.x, comfortable.x, spacious.x),
        (360.0, 360.0, 360.0)
    );
}

fn atlas_keys(ui: &UiDriver) -> usize {
    ui.world().resource::<FontAtlasSet>().len()
}

/// The glyph atlas pays a page per (face, scaled size, weight): the gallery (all three densities,
/// the whole type scale and the four icon sizes) stays within the type scale's budget, and a
/// change of the UI scale starts over instead of adding a second set.
#[test]
fn the_atlas_stays_within_the_type_scale_and_is_cleared_on_a_scale_change() {
    let Some(mut ui) = rig("style_gallery_atlas") else {
        return;
    };
    // 11 text combinations and 4 icon sizes at the default density, plus what Compact and
    // Spacious add (one bold at 12, and 14 regular, 14 semibold and 14 mono).
    let budget = 11 + 4 + 4;
    let at_one = atlas_keys(&ui);
    assert!(
        at_one <= budget,
        "{at_one} atlas keys at scale 1.0, budget {budget}"
    );
    assert!(at_one >= 11, "the gallery should use the scale: {at_one}");

    ui.world_mut().resource_mut::<UiPrefs>().ui_scale = 1.5;
    ui.wait_frames(8);
    let at_one_and_a_half = atlas_keys(&ui);
    println!("atlas keys: {at_one} at scale 1.0, {at_one_and_a_half} at 1.5 (budget {budget})");
    assert!(
        at_one_and_a_half <= budget,
        "{at_one_and_a_half} atlas keys after the scale change: the old pages were not cleared (was {at_one})"
    );
}
