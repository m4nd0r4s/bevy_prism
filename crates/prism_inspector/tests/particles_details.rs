//! The Particles panel on the Details control set (U4, prism-az1.6): categories from the module
//! schema (`#[param(group = "..")]`, else by type), field docs as tooltips, reset arrows against
//! `M::default()` (also for a curve), the live count strip, the commands of both panels in the
//! registry, and the goldens.
//!
//!   cargo test -p prism_inspector --test particles_details

mod common;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use common::shell::{Glow, open_on, shell_rig};
use prism_inspector::panels::particles::{ParticleField, ParticleSnapshot};
use prism_inspector::shell::commands::{CommandRegistry, resolve, run_by_id};
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::theme::Density;
use prism_inspector::widgets::curve_editor::CurveChange;
use prism_inspector::widgets::kit::row::{Category, PropertyRow};
use prism_inspector::widgets::kit::{DetailsPanel, Filter, ItemList, NumberField, RowKey};
use prism_inspector::{DetailsCommand, InspectorUi, InspectorUiCommand, Panel};
use prism_particles::ParticleCurve;

const WINDOW: Vec2 = Vec2::new(1600.0, 1000.0);

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, WINDOW, 1.0)?;
    // The asset whose `lift` was edited (2.4: the default is 1.0) is the one that is shown.
    let edited: UntypedAssetId = {
        let w = ui.world();
        w.resource::<Assets<Glow>>()
            .iter()
            .find(|(_, g)| g.lift == 2.4)
            .map(|(id, _)| id.untyped())
            .expect("the edited asset")
    };
    open_on(&mut ui, Panel::Particles);
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectParticle(edited));
    ui.wait_frames(10);
    Some(ui)
}

fn categories(ui: &mut UiDriver) -> Vec<(String, bool)> {
    let w = ui.world_mut();
    let mut q = w.query::<(Entity, &Category)>();
    let mut v: Vec<(f32, String, bool)> = q
        .iter(w)
        .map(|(e, c)| {
            (
                prism_inspector::testing::node_rect(w, e).min.y,
                c.title.clone(),
                c.expanded,
            )
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, t, x)| (t, x)).collect()
}

fn expand_all(ui: &mut UiDriver) {
    ui.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::ExpandAll));
    ui.wait_frames(8);
}

fn field(ui: &mut UiDriver, name: &str) -> Entity {
    let w = ui.world_mut();
    w.query::<(Entity, &ParticleField)>()
        .iter(w)
        .find(|(_, f)| f.name == name)
        .map(|(e, _)| e)
        .unwrap_or_else(|| panic!("no control for `{name}`"))
}

fn glow_of(ui: &UiDriver) -> Glow {
    let id = ui.world().resource::<InspectorUi>().particle.unwrap();
    let h = id.try_typed::<Glow>().unwrap();
    ui.world()
        .resource::<Assets<Glow>>()
        .get(h)
        .unwrap()
        .clone()
}

#[test]
fn categories_come_from_the_module_schema() {
    let Some(mut ui) = rig("pd_categories") else {
        return;
    };
    // `group = "Motion"` on lift and swirl; by type: a number or a vector is a Parameter, a color
    // is a Color, a curve and a gradient run Over life. The modified category opens by itself.
    assert_eq!(
        categories(&mut ui),
        [
            ("Parameters".to_string(), false),
            ("Motion".to_string(), true),
            ("Colors".to_string(), false),
            ("Over life".to_string(), false),
        ]
    );
    expand_all(&mut ui);
    for name in [
        "count",
        "drift",
        "lift",
        "swirl",
        "tint",
        "size_over_life",
        "color_over_life",
    ] {
        field(&mut ui, name);
    }
}

#[test]
fn a_field_s_doc_is_its_tooltip_and_the_strip_counts_the_capacity() {
    let Some(mut ui) = rig("pd_docs") else {
        return;
    };
    ui.hover_at("row.lift", Vec2::new(0.08, 0.5));
    ui.wait_frames(16);
    ui.expect_text("tooltip.title", "lift");
    ui.expect_text(
        "tooltip.text",
        "How fast a particle rises, in meters per second.",
    );
    ui.move_to(Vec2::new(5.0, 5.0));
    // The strip under the header: the module's capacity (no live count without the diagnostics).
    let w = ui.world_mut();
    let strip = w
        .query_filtered::<&Text, With<prism_inspector::panels::particles::ParticleStrip>>()
        .single(w)
        .unwrap()
        .0
        .clone();
    assert!(strip.starts_with("4,096 capacity"), "{strip}");
}

#[test]
fn reset_arrows_go_back_to_the_module_default_for_a_number_and_for_a_curve() {
    let Some(mut ui) = rig("pd_reset") else {
        return;
    };
    expand_all(&mut ui);
    let modified = |ui: &mut UiDriver, key: &str| {
        let w = ui.world_mut();
        w.query::<(&RowKey, &PropertyRow)>()
            .iter(w)
            .find(|(k, _)| k.0 == key)
            .and_then(|(_, r)| r.modified)
    };
    assert_eq!(modified(&mut ui, "lift"), Some(true));
    assert_eq!(modified(&mut ui, "swirl"), Some(false));
    ui.click("row.lift.reset");
    ui.wait_frames(6);
    assert_eq!(glow_of(&ui).lift, 1.0);
    assert_eq!(modified(&mut ui, "lift"), Some(false));
    // A curve is an editor, not a kit field: the arrow answers through the row.
    let curve = field(&mut ui, "size_over_life");
    let edited = ParticleCurve::constant(5.0);
    ui.world_mut().trigger(CurveChange {
        entity: curve,
        curve: edited.clone(),
        is_final: true,
        restored: false,
    });
    ui.wait_frames(8);
    assert_eq!(glow_of(&ui).size_over_life, edited);
    assert_eq!(modified(&mut ui, "size_over_life"), Some(true));
    ui.click("row.size_over_life.reset");
    ui.wait_frames(8);
    assert_eq!(glow_of(&ui).size_over_life, Glow::default().size_over_life);
    assert_eq!(modified(&mut ui, "size_over_life"), Some(false));
    // The number field's arrow tooltip names the default (`Default 1.00`); a number edit sends
    // the same message as before.
    let lift = field(&mut ui, "lift");
    assert!(ui.world().get::<NumberField>(lift).is_some());
}

#[test]
fn the_primary_button_is_the_vfx_pink_and_the_list_filters_unsaved_modules() {
    let Some(mut ui) = rig("pd_list") else {
        return;
    };
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Particles)
        .unwrap();
    assert_eq!(ui.world().get::<ItemList>(list).unwrap().rows.len(), 2);
    // Nothing is unsaved yet: that chip is empty.
    ui.click("particles.list.chip.unsaved");
    ui.wait_frames(4);
    assert_eq!(
        ui.world()
            .get::<ItemList>(list)
            .unwrap()
            .shown()
            .iter()
            .flatten()
            .count(),
        0
    );
    ui.click("particles.list.chip.all");
    ui.wait_frames(2);
    // The Save as… button wears the pillar's pink (measured on the pixels).
    let r = ui.rect("particles.save");
    let img = ui.screenshot();
    let want =
        prism_inspector::theme::default_color(prism_inspector::theme::token::ACCENT_VFX).to_srgba();
    let p = img.pixel((r.min.x + 4.0) as u32, r.center().y as u32);
    let near = |a: u8, b: f32| (f32::from(a) - b * 255.0).abs() < 12.0;
    assert!(
        near(p[0], want.red) && near(p[1], want.green) && near(p[2], want.blue),
        "the fill {p:?} is the pink {want:?}"
    );
}

// ---- the registry (prism-az1.51) -------------------------------------------------------------------

#[test]
fn the_panels_register_their_commands_and_they_run() {
    let Some(mut ui) = rig("pd_commands") else {
        return;
    };
    let ids = |ui: &UiDriver| -> Vec<String> {
        resolve(ui.world())
            .into_iter()
            .map(|c| c.id.to_string())
            .collect()
    };
    // Static commands exist for both panels whatever is open.
    {
        let reg = ui.world().resource::<CommandRegistry>();
        for id in [
            "materials.filter.modified",
            "materials.expand_all",
            "materials.preview.mesh.cube",
            "materials.preview.light.sun",
            "materials.reset_modified",
            "materials.save_as",
            "particles.filter.favorites",
            "particles.collapse_all",
            "particles.save",
            "particles.save_as",
            "particles.sweep",
        ] {
            assert!(reg.get(id).is_some(), "no command `{id}`");
        }
    }
    // With Particles open, its commands are listed and the Materials ones are not; "Go to field"
    // has one entry per field of the module.
    let now = ids(&ui);
    assert!(now.iter().any(|i| i == "particles.filter.modified"));
    assert!(!now.iter().any(|i| i == "materials.filter.modified"));
    for f in [
        "lift",
        "swirl",
        "count",
        "tint",
        "drift",
        "size_over_life",
        "color_over_life",
    ] {
        assert!(
            now.iter().any(|i| *i == format!("go.field.{f}")),
            "go.field.{f}"
        );
    }
    // A filter command picks the chip; a "go to field" types the name into the search field.
    assert!(run_by_id(ui.world_mut(), "particles.filter.modified"));
    ui.wait_frames(6);
    {
        let w = ui.world_mut();
        let f = w.query::<&DetailsPanel>().single(w).unwrap().filter;
        assert_eq!(f, Filter::Modified);
    }
    assert!(run_by_id(ui.world_mut(), "particles.filter.all"));
    assert!(run_by_id(ui.world_mut(), "go.field.swirl"));
    ui.wait_frames(10);
    let keys: Vec<String> = {
        let w = ui.world_mut();
        w.query::<&RowKey>().iter(w).map(|k| k.0.clone()).collect()
    };
    assert_eq!(keys, ["swirl"]);
    // The sweep command flips the switch the panel shows.
    assert!(run_by_id(ui.world_mut(), "particles.sweep"));
    ui.wait_frames(4);
    assert!(
        ui.world()
            .resource::<prism_inspector::panels::particles::ParticleSweep>()
            .on
    );
    // The Materials commands: with that panel open they are listed, and Reset runs the same
    // message as the arrows.
    open_on(&mut ui, Panel::Materials);
    ui.wait_frames(6);
    let now = ids(&ui);
    assert!(now.iter().any(|i| i == "materials.filter.modified"));
    assert!(now.iter().any(|i| i == "go.field.roughness"));
    assert!(now.iter().any(|i| i == "materials.reset_modified"));
    assert!(run_by_id(ui.world_mut(), "materials.reset_modified"));
    ui.wait_frames(6);
    let m = ui
        .world()
        .resource::<prism_inspector_core::InspectorModel>();
    let look = m
        .materials
        .iter()
        .find(|m| m.type_name.ends_with("Look"))
        .unwrap();
    assert!(
        look.params
            .iter()
            .chain(&look.variants)
            .all(|p| !p.is_modified()),
        "every field went back to its default"
    );
    let _ = ParticleSnapshot::default();
}

// ---- goldens -------------------------------------------------------------------------------------

#[test]
fn the_particles_panel_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    for (density, name) in [
        (Density::Comfortable, "particles_panel_comfortable"),
        (Density::Compact, "particles_panel_compact"),
    ] {
        let Some(mut ui) = shell_rig(&format!("pd_golden_{name}"), Vec2::new(1000.0, 940.0), 1.0)
        else {
            return;
        };
        open_on(&mut ui, Panel::Particles);
        if density != Density::Comfortable {
            run_by_id(
                ui.world_mut(),
                &format!("settings.density.{}", density.label().to_ascii_lowercase()),
            );
            ui.wait_frames(10);
        }
        let edited = {
            let w = ui.world();
            w.resource::<Assets<Glow>>()
                .iter()
                .find(|(_, g)| g.lift == 2.4)
                .map(|(id, _)| id.untyped())
                .unwrap()
        };
        ui.world_mut()
            .write_message(InspectorUiCommand::SelectParticle(edited));
        ui.wait_frames(8);
        expand_all(&mut ui);
        ui.wait_frames(8);
        ui.golden(
            &format!("{name}_list"),
            Crop::Id("particles.list", 0.0),
            tol,
        );
        ui.golden(
            &format!("{name}_fields"),
            Crop::Id("particles.details", 0.0),
            tol,
        );
    }
}
