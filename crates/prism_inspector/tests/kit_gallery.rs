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
    // The whole block, laid out like the mockup (`docs/ux/mockups/details_controls.png`).
    for d in Density::ALL {
        let block = ids::block(d);
        ui.save(
            &format!("kit_block_{}", d.label().to_lowercase()),
            Crop::Id(&block, 16.0),
        );
    }
    for d in Density::ALL {
        for card in CARDS {
            let id = ids::card(d, card);
            let name = format!("kit_{}_{card}", d.label().to_lowercase());
            ui.golden(&name, Crop::Id(&id, 0.0), TOL);
            // The pictures the report and the guide link to.
            ui.save(&name, Crop::Id(&id, 0.0));
        }
    }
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

/// What the primary button draws: a light accent fill with a **dark** label, measured on the
/// rendered pixels (the contrast failure of U1's pictures was light text on this fill).
#[test]
fn the_primary_button_draws_a_dark_label_on_the_light_accent_fill() {
    use prism_inspector::theme::{colors::default_color, token};
    let Some(mut ui) = rig("kit_primary_pixels", 1.0) else {
        return;
    };
    let id = ids::widget(Density::Comfortable, "save");
    let img = ui.crop(Crop::Id(&id, 0.0));
    let lum =
        |p: &[u8]| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
    let mut px: Vec<(f32, [u8; 4])> = img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (lum(p), *p))
        .collect();
    px.sort_by(|a, b| a.0.total_cmp(&b.0));
    let darkest = px[0].0;
    // The fill is what most pixels are.
    let mut counts = std::collections::HashMap::new();
    for (_, p) in &px {
        *counts.entry(*p).or_insert(0usize) += 1;
    }
    let fill = counts.into_iter().max_by_key(|(_, n)| *n).unwrap().0;
    let want = bevy::color::Srgba::from(default_color(token::ACCENT_GRAPH));
    let near = |a: u8, b: f32| (f32::from(a) / 255.0 - b).abs() < 0.12;
    assert!(
        near(fill[0], want.red) && near(fill[1], want.green) && near(fill[2], want.blue),
        "the fill of the primary button is not the accent: {fill:?}"
    );
    let fill_lum = lum(&fill);
    assert!(fill_lum > 120.0, "a light fill: {fill_lum}");
    assert!(
        darkest < fill_lum * 0.4,
        "a dark label on the light fill: the darkest pixel is {darkest}, the fill {fill_lum}"
    );
}

/// Every interactive widget of the kit carries a `TestId` (§7.2): an entity that takes the
/// keyboard (`TabIndex`) or answers the pointer by hovering (`Hovered`) in the gallery has one. The
/// Feathers widgets inside a color field (its popup button) are Feathers' own and are not ours to
/// name.
#[test]
fn every_interactive_kit_widget_has_a_test_id() {
    use bevy::input_focus::tab_navigation::TabIndex;
    use bevy::picking::hover::Hovered;
    use prism_inspector::testing::TestId;
    let Some(mut ui) = rig("kit_test_ids", 1.0) else {
        return;
    };
    let w = ui.world_mut();
    let mut q = w.query_filtered::<(Entity, Option<&Name>), Or<(With<TabIndex>, With<Hovered>)>>();
    let candidates: Vec<(Entity, String)> = q
        .iter(w)
        .map(|(e, n)| (e, n.map(ToString::to_string).unwrap_or_default()))
        .collect();
    assert!(
        candidates.len() > 100,
        "the gallery has interactive widgets: {}",
        candidates.len()
    );
    let mut missing = Vec::new();
    for (e, name) in candidates {
        if w.get::<TestId>(e).is_some() {
            continue;
        }
        // Inside a color field's Feathers swatch?
        let mut a = w.get::<ChildOf>(e).map(ChildOf::parent);
        let mut feathers = false;
        while let Some(p) = a {
            if w.get::<bevy::feathers::controls::ColorInputValue>(p)
                .is_some()
            {
                feathers = true;
                break;
            }
            a = w.get::<ChildOf>(p).map(ChildOf::parent);
        }
        if !feathers
            && w.get::<bevy::feathers::controls::ColorInputValue>(e)
                .is_none()
        {
            missing.push(format!("{e:?} {name}"));
        }
    }
    assert!(
        missing.is_empty(),
        "interactive widgets without a TestId: {missing:?}"
    );
}

/// The live demo of the window example: a split the pointer resizes and a note typed into.
#[test]
fn the_split_and_notes_demo_of_the_window_example_works() {
    use prism_inspector::gallery_kit::spawn_split_demo;
    let Some(mut ui) = UiDriver::new(
        "kit_split_demo",
        UiConfig {
            size: Vec2::new(900.0, 300.0),
            ..default()
        },
        |_| {},
    ) else {
        return;
    };
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| spawn_split_demo(c, &theme, stage));
    ui.wait_frames(6);
    let before = ui.rect("gallery.split.view.first").width();
    let h = ui.rect("gallery.split.view.handle").center();
    ui.drag(h, h + Vec2::new(80.0, 0.0));
    let after = ui.rect("gallery.split.view.first").width();
    assert!((after - before - 80.0).abs() < 1.0, "{before} -> {after}");
    ui.click("gallery.split.note");
    ui.type_text("!");
    assert!(ui.text("gallery.split.note").contains('!'));
}

/// A block is as big as what is in it: no card sticks out of it (the crops of the report are the
/// block's box).
#[test]
fn a_block_contains_its_cards() {
    let Some(mut ui) = rig("kit_block_bounds", 1.0) else {
        return;
    };
    for d in Density::ALL {
        let block = ui.rect(&ids::block(d));
        for card in CARDS {
            let c = ui.rect(&ids::card(d, card));
            assert!(
                c.min.x >= block.min.x - 0.5
                    && c.max.x <= block.max.x + 0.5
                    && c.max.y <= block.max.y + 0.5,
                "{} {card}: {c:?} sticks out of {block:?}",
                d.label()
            );
        }
    }
}
