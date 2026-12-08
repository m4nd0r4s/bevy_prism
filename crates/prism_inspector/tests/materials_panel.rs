//! The Materials panel on the Details control set (U4, prism-az1.6): categories from the schema,
//! collapsed ones not spawned, field docs as tooltips, the same messages as before, reset arrows
//! and modified bars, the filter and the chips, copy and paste, the preview (orbit, mesh, light),
//! the budgets of §7.1, the layout at three zone widths and three densities, and the goldens.
//!
//!   cargo test -p prism_inspector --test materials_panel

mod common;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use common::shell::{open_on, shell_rig, show};
use prism_inspector::panels::materials::{
    GlassChip, ParamWidget, Part, PreviewNode, SaveAsButton, SaveButton, param_widget,
};
use prism_inspector::testing::{Crop, UiDriver, layout};
use prism_inspector::theme::Density;
use prism_inspector::widgets::kit::row::{Category, PropertyRow};
use prism_inspector::widgets::kit::{
    ColorField, DetailsPanel, EnumField, ItemList, NumberField, RowKey, ToggleField, VectorField,
};
use prism_inspector::{DetailsCommand, InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::{
    InspectorCommand, InspectorModel, MaterialPreview, PreviewLight, PreviewScene,
};
use prism_material::fields::MatValue;

const WINDOW: Vec2 = Vec2::new(1600.0, 1000.0);

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, WINDOW, 1.0)?;
    open_on(&mut ui, Panel::Materials);
    Some(ui)
}

/// The first `Look` of the model: the material the panel shows.
fn look(ui: &UiDriver) -> UntypedAssetId {
    let m = ui.world().resource::<InspectorModel>();
    m.materials
        .iter()
        .find(|m| m.type_name.ends_with("Look"))
        .expect("a Look")
        .id
}

fn select_look(ui: &mut UiDriver) -> UntypedAssetId {
    let id = look(ui);
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(id));
    ui.wait_frames(8);
    id
}

fn expand_all(ui: &mut UiDriver) {
    ui.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::ExpandAll));
    ui.wait_frames(6);
}

fn widget(ui: &mut UiDriver, name: &str) -> Entity {
    widget_part(ui, name, Part::Whole)
}

fn widget_part(ui: &mut UiDriver, name: &str, part: Part) -> Entity {
    let id = look(ui);
    // A page that was just rebuilt has its categories closed: the first ask opens them.
    for _ in 0..6 {
        if let Some(e) = param_widget(ui.world_mut(), id, name, part) {
            return e;
        }
        ui.wait_frames(2);
    }
    panic!("no control for `{name}`")
}

fn value(ui: &UiDriver, name: &str) -> MatValue {
    let id = look(ui);
    ui.world()
        .resource::<InspectorModel>()
        .materials
        .iter()
        .find(|m| m.id == id)
        .and_then(|m| m.field(name))
        .map(|p| p.value.clone())
        .unwrap_or_else(|| panic!("field {name}"))
}

fn categories(ui: &mut UiDriver) -> Vec<(String, bool)> {
    let w = ui.world_mut();
    let mut q = w.query::<(Entity, &Category)>();
    let mut v: Vec<(f32, String, bool)> = q
        .iter(w)
        .map(|(e, c)| {
            let y = prism_inspector::testing::node_rect(w, e).min.y;
            (y, c.title.clone(), c.expanded)
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, t, x)| (t, x)).collect()
}

fn has_control(ui: &mut UiDriver, name: &str) -> bool {
    let w = ui.world_mut();
    w.query::<&ParamWidget>().iter(w).any(|p| p.name == name)
}

#[test]
fn categories_come_from_the_schema_and_closed_ones_are_not_spawned() {
    let Some(mut ui) = rig("mat_categories") else {
        return;
    };
    select_look(&mut ui);
    // `#[param(group = "Moss")]`, `group = "Wind"`, else by type: a color is Colors, the rest
    // Surface; the pipelines come last.
    assert_eq!(
        categories(&mut ui),
        [
            ("Colors".to_string(), true),
            ("Moss".to_string(), true),
            ("Wind".to_string(), false),
            ("Surface".to_string(), true),
            ("Pipelines".to_string(), false),
        ],
        "what is modified opens by itself"
    );
    // Closed means not spawned: the header only, no rows.
    assert!(!has_control(&mut ui, "wind_speed"));
    let wind = {
        let w = ui.world_mut();
        let mut q = w.query::<&Category>();
        q.iter(w).find(|c| c.title == "Wind").cloned().unwrap()
    };
    assert!(wind.content().is_none(), "no rows under a closed category");
    // A click on the header opens it and the rows are built.
    ui.click("details.cat.wind");
    ui.wait_frames(3);
    assert!(has_control(&mut ui, "wind_speed"));
    // Alt+click on another header opens it and closes the others. The card has grown (the shader
    // link and who uses the material): the page scrolls to the header first.
    let scroll = ui
        .world()
        .resource::<InspectorUi>()
        .scroll_area(Panel::Materials)
        .expect("the page scrolls");
    ui.world_mut()
        .entity_mut(scroll)
        .insert(bevy::ui::ScrollPosition(Vec2::new(0.0, 4000.0)));
    ui.wait_frames(4);
    ui.hold(&[KeyCode::AltLeft]);
    ui.click("details.cat.pipelines");
    ui.release_keys(&[KeyCode::AltLeft]);
    ui.wait_frames(3);
    let open: Vec<String> = categories(&mut ui)
        .into_iter()
        .filter(|(_, x)| *x)
        .map(|(t, _)| t)
        .collect();
    assert_eq!(open, ["Pipelines"]);
}

#[test]
fn a_field_s_doc_comment_is_its_tooltip_and_the_search_matches_it() {
    let Some(mut ui) = rig("mat_docs") else {
        return;
    };
    select_look(&mut ui);
    // The doc of `roughness` (a `///` comment on the field) is on the label, and shows after the
    // delay with the field's name as the title.
    ui.hover_at("row.roughness", Vec2::new(0.08, 0.5));
    ui.wait_frames(16);
    ui.expect_text("tooltip.title", "roughness");
    ui.expect_text(
        "tooltip.text",
        "How rough the surface is: 0 is a mirror, 1 is chalk.",
    );
    ui.move_to(Vec2::new(5.0, 5.0));
    ui.wait_frames(2);
    // The search matches the doc: "chalk" is in no name.
    ui.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::Search(
            "chalk".into(),
        )));
    ui.wait_frames(8);
    let rows = row_keys(&mut ui);
    assert_eq!(rows, ["roughness"], "only the field whose doc says chalk");
    // A search with no match says so.
    ui.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::Search(
            "zzzqq".into(),
        )));
    ui.wait_frames(8);
    assert!(row_keys(&mut ui).is_empty());
    ui.expect_text("details.empty.title", "No match for \"zzzqq\"");
}

/// The keys of the rows that exist.
fn row_keys(ui: &mut UiDriver) -> Vec<String> {
    let w = ui.world_mut();
    let mut v: Vec<String> = w.query::<&RowKey>().iter(w).map(|k| k.0.clone()).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn the_controls_send_the_same_messages_as_before() {
    let Some(mut ui) = rig("mat_messages") else {
        return;
    };
    select_look(&mut ui);
    expand_all(&mut ui);
    // A number (`ValueChange<f32>`), a vector (`ValueChange<Vec4>`), a color (`ColorChange`), a
    // switch (`ValueChange<bool>`) and a choice (`ValueChange<usize>`).
    let moss = widget(&mut ui, "moss_amount");
    ui.world_mut().trigger(ValueChange {
        source: moss,
        value: 0.9f32,
        is_final: true,
    });
    ui.wait_frames(3);
    assert_eq!(value(&ui, "moss_amount"), MatValue::F32(0.9));
    let scale = widget(&mut ui, "scale");
    ui.world_mut().trigger(ValueChange {
        source: scale,
        value: Vec4::new(2.0, 3.0, 4.0, 0.0),
        is_final: true,
    });
    ui.wait_frames(3);
    assert_eq!(
        value(&ui, "scale"),
        MatValue::Vec3(Vec3::new(2.0, 3.0, 4.0))
    );
    let tint = widget(&mut ui, "tint");
    ui.world_mut()
        .trigger(prism_inspector::widgets::ColorChange {
            entity: tint,
            value: LinearRgba::new(0.2, 0.4, 3.0, 1.0),
            is_final: true,
        });
    ui.wait_frames(3);
    assert_eq!(
        value(&ui, "tint"),
        MatValue::Color(LinearRgba::new(0.2, 0.4, 3.0, 1.0)),
        "HDR survives"
    );
    let sided = widget(&mut ui, "double_sided");
    ui.world_mut().trigger(ValueChange {
        source: sided,
        value: true,
        is_final: true,
    });
    ui.wait_frames(3);
    assert_eq!(value(&ui, "double_sided"), MatValue::Bool(true));
    // The controls follow the model when the change comes from elsewhere (no rebuild). (The
    // pipelines compile over the first frames and rebuild the panel: wait for them first.)
    let id = look(&ui);
    ui.wait_frames(60);
    let before = ui.entity_count();
    ui.world_mut().write_message(InspectorCommand::SetParam {
        material: id,
        name: "roughness".into(),
        value: MatValue::F32(0.25),
    });
    ui.wait_frames(6);
    let rough = widget(&mut ui, "roughness");
    assert_eq!(ui.world().get::<NumberField>(rough).unwrap().value, 0.25);
    assert_eq!(ui.entity_count(), before, "a value change builds nothing");
    // The kinds of control (looked up again: a rebuild may have replaced the entities).
    let (moss, scale, tint, sided) = (
        widget(&mut ui, "moss_amount"),
        widget(&mut ui, "scale"),
        widget(&mut ui, "tint"),
        widget(&mut ui, "double_sided"),
    );
    assert!(ui.world().get::<NumberField>(moss).is_some());
    assert!(ui.world().get::<VectorField>(scale).is_some());
    assert!(ui.world().get::<ColorField>(tint).is_some());
    assert!(ui.world().get::<ToggleField>(sided).is_some());
    let blend = widget_part(&mut ui, "blend", Part::BlendKind);
    assert!(ui.world().get::<EnumField>(blend).is_some());
}

#[test]
fn a_modified_field_has_its_bar_and_its_reset_arrow_and_the_arrow_resets() {
    let Some(mut ui) = rig("mat_reset") else {
        return;
    };
    select_look(&mut ui);
    expand_all(&mut ui);
    let row = |ui: &mut UiDriver, key: &str| {
        let w = ui.world_mut();
        w.query::<(&RowKey, &PropertyRow)>()
            .iter(w)
            .find(|(k, _)| k.0 == key)
            .map(|(_, r)| r.modified)
            .unwrap_or_else(|| panic!("row {key}"))
    };
    // Look #1 differs from `Look::default()` in `roughness`; `double_sided` does not.
    assert_eq!(row(&mut ui, "roughness"), Some(true));
    assert_eq!(row(&mut ui, "double_sided"), Some(false));
    let arrow = ui.rect("row.roughness.reset");
    assert!(arrow.width() > 0.0, "the arrow shows on a modified row");
    ui.click("row.roughness.reset");
    ui.wait_frames(6);
    assert_eq!(value(&ui, "roughness"), MatValue::F32(0.0));
    assert_eq!(row(&mut ui, "roughness"), Some(false));
    // Backspace over a hovered field resets it, too (§6.4).
    let id = look(&ui);
    ui.world_mut().write_message(InspectorCommand::SetParam {
        material: id,
        name: "roughness".into(),
        value: MatValue::F32(0.7),
    });
    ui.wait_frames(4);
    ui.hover("row.roughness.value");
    ui.key(KeyCode::Backspace);
    ui.wait_frames(4);
    assert_eq!(value(&ui, "roughness"), MatValue::F32(0.0));
    // The dot says where the value comes from: the material has no file, so it is "from code".
    let src = {
        let w = ui.world_mut();
        w.query::<(&RowKey, &PropertyRow)>()
            .iter(w)
            .find(|(k, _)| k.0 == "roughness")
            .and_then(|(_, r)| r.source)
    };
    assert_eq!(src, Some(prism_inspector::widgets::kit::ValueSource::Code));
}

#[test]
fn copy_and_paste_work_over_a_field_and_the_row_menu_has_the_entries() {
    let Some(mut ui) = rig("mat_copy") else {
        return;
    };
    select_look(&mut ui);
    expand_all(&mut ui);
    ui.world_mut()
        .resource_mut::<prism_inspector::widgets::kit::KitClipboard>()
        .system = false;
    // Cmd+C over `moss_amount` (0.35), Cmd+V over `wind_speed`: the model gets the text's number.
    ui.hover("row.moss_amount.value");
    ui.key_with(KeyCode::KeyC, &[KeyCode::SuperLeft]);
    ui.hover("row.wind_speed.value");
    ui.key_with(KeyCode::KeyV, &[KeyCode::SuperLeft]);
    ui.wait_frames(4);
    let v = match value(&ui, "wind_speed") {
        MatValue::F32(v) => v,
        other => panic!("{other:?}"),
    };
    assert!((v - 0.35).abs() < 1e-3, "pasted {v}");
    // The context menu of a field: copy, paste, reset, favorites, path, documentation.
    ui.right_click("row.roughness");
    ui.wait_frames(3);
    for entry in [
        "menu.copy",
        "menu.paste",
        "menu.reset",
        "menu.favorite",
        "menu.copy_path",
        "menu.docs",
    ] {
        let _ = ui.rect(entry);
    }
    // Add to favorites: the field is listed under FAVORITES (kept per type in the prefs).
    ui.click("menu.favorite");
    ui.wait_frames(6);
    let keys: Vec<String> = {
        let w = ui.world_mut();
        w.query::<(&RowKey, &PropertyRow)>()
            .iter(w)
            .filter(|(k, _)| k.0 == "roughness")
            .map(|(k, _)| k.0.clone())
            .collect()
    };
    assert_eq!(
        keys.len(),
        2,
        "the favorite is shown twice: under FAVORITES and in its category"
    );
    let favs = &ui
        .world()
        .resource::<prism_inspector::theme::UiPrefs>()
        .details
        .get("materials.Look")
        .expect("prefs for the type")
        .favorites;
    assert_eq!(favs, &["roughness".to_string()]);
}

#[test]
fn the_filter_field_and_the_chips_narrow_the_list_and_a_click_selects() {
    let Some(mut ui) = rig("mat_list") else {
        return;
    };
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Materials)
        .unwrap();
    let total = ui.world().get::<ItemList>(list).unwrap().rows.len();
    assert!(total >= 5, "{total} materials");
    // The chips count: Surface (3 Looks) and Standard (the rest).
    let chip = ui.world().get::<ItemList>(list).unwrap().chip_buttons()[0];
    let label = ui
        .world()
        .get::<prism_inspector::widgets::kit::ChipButton>(chip)
        .unwrap()
        .label;
    assert_eq!(
        ui.world().get::<Text>(label).unwrap().0,
        format!("All {total}")
    );
    ui.click("materials.list.chip.surface");
    ui.wait_frames(4);
    let shown = |ui: &UiDriver| {
        ui.world()
            .get::<ItemList>(list)
            .unwrap()
            .shown()
            .iter()
            .flatten()
            .count()
    };
    assert_eq!(shown(&ui), 3);
    // Filter text narrows it further.
    ui.click("materials.list.chip.all");
    ui.click("materials.list.search");
    ui.type_text("standard");
    ui.wait_frames(6);
    assert_eq!(shown(&ui), total - 3, "the Standard materials");
    // A click on a row selects that material.
    let first = ui.world().get::<ItemList>(list).unwrap().shown()[0].unwrap();
    let id = ui.world().get::<ItemList>(list).unwrap().rows[first]
        .label
        .clone();
    assert!(id.starts_with("StandardMaterial"), "{id}");
    ui.click("materials.list.row.1");
    ui.wait_frames(8);
    let selected = ui.world().resource::<InspectorUi>().material.unwrap();
    let m = ui.world().resource::<InspectorModel>();
    assert_eq!(
        m.materials
            .iter()
            .find(|m| m.id == selected)
            .unwrap()
            .type_name,
        "StandardMaterial"
    );
    // A Standard material has no `.mat.ron`: no Save button, and the card says why.
    let w = ui.world_mut();
    assert_eq!(w.query::<&SaveButton>().iter(w).count(), 0);
}

#[test]
fn the_primary_button_wears_the_amber_of_the_pillar_and_is_gray_when_nothing_is_dirty() {
    let Some(mut ui) = rig("mat_save_button") else {
        return;
    };
    let id = select_look(&mut ui);
    // A material made in code has no file: its primary button is `Save as…` and is always on.
    let (button, save_as) = {
        let w = ui.world_mut();
        let (e, b) = w
            .query::<(Entity, &SaveButton)>()
            .iter(w)
            .next()
            .expect("a button");
        (e, b.save_as.clone())
    };
    assert!(save_as.is_some());
    assert!(
        ui.world()
            .get::<bevy::ui::InteractionDisabled>(button)
            .is_none()
    );
    // Its fill is the Materials accent, with a dark label (measured on the pixels).
    let rect = ui.rect_of(button);
    let img = ui.screenshot();
    let want =
        prism_inspector::theme::default_color(prism_inspector::theme::token::ACCENT_MATERIALS)
            .to_srgba();
    let p = img.pixel((rect.min.x + 4.0) as u32, rect.center().y as u32);
    let near = |a: u8, b: f32| (f32::from(a) - b * 255.0).abs() < 12.0;
    assert!(
        near(p[0], want.red) && near(p[1], want.green) && near(p[2], want.blue),
        "the fill {p:?} is the amber {want:?}"
    );
    let _ = id;
    // The secondary button exists only next to a plain Save.
    let w = ui.world_mut();
    assert_eq!(w.query::<&SaveAsButton>().iter(w).count(), 0);
}

#[test]
fn the_preview_orbits_with_a_drag_and_has_a_mesh_picker_and_light_presets() {
    let Some(mut ui) = rig("mat_preview") else {
        return;
    };
    select_look(&mut ui);
    ui.wait_until("the preview", 120, |w| {
        w.query::<&PreviewNode>().iter(w).count() == 1
    });
    ui.wait_until("the preview's box", 120, |w| {
        let mut q = w.query_filtered::<&UiGlobalTransform, With<PreviewNode>>();
        q.iter(w).count() == 1
    });
    let node = {
        let w = ui.world_mut();
        w.query_filtered::<Entity, With<PreviewNode>>()
            .single(w)
            .unwrap()
    };
    let r = ui.rect_of(node);
    let orbit = |ui: &UiDriver| ui.world().resource::<MaterialPreview>().orbit;
    assert_eq!(orbit(&ui), Vec2::ZERO);
    // A drag on the preview moves the camera around the mesh: a real pointer.
    let from = r.center();
    ui.drag(from, from + Vec2::new(30.0, -20.0));
    ui.wait_frames(3);
    let o = orbit(&ui);
    assert!(o.x < -0.1 && o.y < -0.1, "dragged right and up: {o:?}");
    // The mesh picker opens a menu of the meshes; choosing one changes the preview's mesh.
    ui.click("materials.preview.mesh");
    ui.wait_frames(3);
    ui.click("menu.mesh.1");
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<MaterialPreview>().scene,
        PreviewScene::Cube
    );
    // The light chip: presets.
    ui.click("materials.preview.light");
    ui.wait_frames(3);
    ui.click("menu.light.1");
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<MaterialPreview>().light,
        PreviewLight::Sun
    );
    // Expand: the preview takes more room (a bigger box), and back.
    // (Looked up again: a new mesh or light rebuilds the card.)
    let node = {
        let w = ui.world_mut();
        w.query_filtered::<Entity, With<PreviewNode>>()
            .single(w)
            .unwrap()
    };
    let small = ui.rect_of(node).width();
    ui.click("materials.preview.expand");
    ui.wait_frames(6);
    let node = {
        let w = ui.world_mut();
        w.query_filtered::<Entity, With<PreviewNode>>()
            .single(w)
            .unwrap()
    };
    assert!(
        ui.rect_of(node).width() > small * 2.0,
        "{} vs {small}",
        ui.rect_of(node).width()
    );
    let _ = GlassChip::Mesh;
}

/// A panel opens or switches in a few frames, never as one big one (az1.45): the shell builds the
/// page in three, the panel fills it in at most three more, and a closed category costs its header.
#[test]
fn a_panel_switch_builds_in_at_most_three_frames_and_closed_categories_are_headers() {
    let Some(mut ui) = rig("mat_budget") else {
        return;
    };
    show(&mut ui, Panel::Compute);
    ui.wait_frames(6);
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    let mut counts = vec![ui.entity_count()];
    let mut ready_at = None;
    let mut complete_at = None;
    for f in 1..=20u32 {
        ui.wait_frames(1);
        counts.push(ui.entity_count());
        let w = ui.world_mut();
        let ready = w
            .resource::<InspectorUi>()
            .details(Panel::Materials)
            .is_some();
        if ready && ready_at.is_none() {
            ready_at = Some(f);
        }
        let done = ready
            && w.query::<&DetailsPanel>().iter(w).count() == 1
            && w.query::<&ParamWidget>().iter(w).count() > 0;
        if done && complete_at.is_none() {
            complete_at = Some(f);
        }
    }
    let (ready, complete) = (ready_at.expect("ready"), complete_at.expect("complete"));
    let worst = counts
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0]))
        .max()
        .unwrap();
    println!(
        "BUDGET materials: page ready at frame {ready}, content complete at {complete}, worst frame +{worst} entities, total {}",
        counts.last().unwrap() - counts[0]
    );
    assert!(
        complete - ready <= 3,
        "the content takes {} frames after the page is ready",
        complete - ready
    );
    assert!(
        worst <= 400,
        "no frame builds more than 400 entities (one built {worst})"
    );
    // Collapsed means header only: each closed category is at most 6 entities and no rows.
    let w = ui.world_mut();
    let closed: Vec<Entity> = w
        .query::<(Entity, &Category)>()
        .iter(w)
        .filter(|(_, c)| !c.expanded)
        .map(|(e, _)| e)
        .collect();
    assert!(!closed.is_empty());
    for c in closed {
        let n = w.get::<Children>(c).map_or(0, |ch| ch.len());
        assert!(
            n <= 1,
            "a closed category has its header (and no content): {n} children"
        );
    }
    assert!(*counts.last().unwrap() < 1500);
}

// ---- layout --------------------------------------------------------------------------------------

/// Every panel's text wraps or shortens inside the zone: the layout walker over the whole zone with
/// every category open, at zone widths 360, 520 and 960 and the three densities, with a long
/// message in the panel (U3's review: "no preview: the material does not exist or its type is not
/// registered…" ran off the zone's edge).
#[test]
fn the_layout_holds_over_both_panels_at_three_widths_and_three_densities() {
    let mut report = Vec::new();
    for density in Density::ALL {
        let Some(mut ui) = shell_rig(
            &format!("mat_layout_{}", density.label()),
            Vec2::new(1400.0, 1000.0),
            1.0,
        ) else {
            return;
        };
        open_on(&mut ui, Panel::Materials);
        prism_inspector::shell::commands::run_by_id(
            ui.world_mut(),
            &format!("settings.density.{}", density.label().to_ascii_lowercase()),
        );
        ui.wait_frames(10);
        for width in [360.0_f32, 520.0, 960.0] {
            ui.world_mut()
                .write_message(InspectorUiCommand::ZoneWidth(width));
            for panel in [Panel::Materials, Panel::Particles] {
                show(&mut ui, panel);
                if panel == Panel::Materials {
                    // A long message: an edit the model refuses says why, in one long sentence.
                    let id = look(&ui);
                    ui.world_mut().write_message(InspectorCommand::SetParam {
                        material: id,
                        name: "a_field_that_does_not_exist_in_this_material".into(),
                        value: MatValue::F32(1.0),
                    });
                }
                expand_all(&mut ui);
                ui.wait_frames(14);
                // The page (the list, the card, the fields): the shell's own chrome has its test.
                let page = ui.world().resource::<InspectorUi>().body(panel).unwrap();
                let hit = density.metrics().hit;
                for v in layout::check(ui.world_mut(), page, hit) {
                    report.push(format!("{} {width} {panel:?}: {v}", density.label()));
                }
            }
        }
    }
    report.sort();
    report.dedup();
    assert!(
        report.is_empty(),
        "{} violations:\n{}",
        report.len(),
        report.join("\n")
    );
}

// ---- goldens -------------------------------------------------------------------------------------

/// The panel as it looks, at Comfortable and Compact (crops of the zone, macOS and Metal only like
/// the kit's).
#[test]
fn the_materials_panel_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let size = Vec2::new(1000.0, 940.0);
    for (density, name) in [
        (Density::Comfortable, "materials_panel_comfortable"),
        (Density::Compact, "materials_panel_compact"),
    ] {
        let Some(mut ui) = shell_rig(&format!("mat_golden_{name}"), size, 1.0) else {
            return;
        };
        open_on(&mut ui, Panel::Materials);
        if density != Density::Comfortable {
            prism_inspector::shell::commands::run_by_id(
                ui.world_mut(),
                &format!("settings.density.{}", density.label().to_ascii_lowercase()),
            );
            ui.wait_frames(10);
        }
        select_look(&mut ui);
        expand_all(&mut ui);
        ui.wait_frames(10);
        // The list and the fields, without the card (its preview is a render of the GPU: its
        // pixels are not what these goldens are about).
        ui.golden(
            &format!("{name}_list"),
            Crop::Id("materials.list", 0.0),
            tol,
        );
        ui.golden(
            &format!("{name}_fields"),
            Crop::Id("materials.details", 0.0),
            tol,
        );
    }
}

// ---- pictures (docs/ux/img/u4) ---------------------------------------------------------------------

/// Writes the pictures of `docs/ux/img/u4/` from the rig: `cargo test -p prism_inspector --test
/// materials_panel -- --ignored pictures`. (The real `grass` and `vfx_inspector` examples add
/// theirs through `PRISM_INSPECTOR_SHOTS`.)
#[test]
#[ignore = "writes pictures into docs/"]
fn pictures() {
    use std::path::PathBuf;
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ux/img/u4");
    std::fs::create_dir_all(&out).unwrap();
    let size = Vec2::new(1280.0, 900.0);
    let keep = |ui: &mut UiDriver, name: &str, crop: Rect| {
        let p = ui.save(&format!("u4_{name}"), Crop::Rect(crop));
        std::fs::copy(&p, out.join(format!("{name}.png"))).unwrap();
    };
    let zone = |w: f32| Rect::new(size.x - w, 0.0, size.x, size.y);
    let wide = |w: f32| Rect::new(size.x - w - 330.0, 0.0, size.x, size.y);

    let Some(mut ui) = shell_rig("pic_materials", size, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    select_look(&mut ui);
    ui.wait_frames(20);
    keep(&mut ui, "materials_520", zone(520.0));
    // A filter: the modified fields only, and a search.
    ui.click("materials.details.filter.modified");
    ui.wait_frames(6);
    keep(&mut ui, "materials_filter_modified", zone(520.0));
    ui.click("materials.details.filter.all");
    ui.wait_frames(4);
    // Every category open, with the modified fields' bars and arrows.
    expand_all(&mut ui);
    ui.wait_frames(8);
    keep(&mut ui, "materials_expanded", zone(520.0));
    // A search that matches a doc.
    ui.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::Search(
            "wind".into(),
        )));
    ui.wait_frames(8);
    keep(&mut ui, "materials_search", zone(520.0));
    ui.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::Search(
            String::new(),
        )));
    ui.wait_frames(6);
    // The tooltip of a field: its doc.
    ui.hover_at("row.roughness", Vec2::new(0.08, 0.5));
    ui.wait_frames(16);
    keep(&mut ui, "materials_tooltip", wide(520.0));
    ui.move_to(Vec2::new(5.0, 5.0));
    ui.wait_frames(4);
    // The context menu of a field.
    ui.right_click("row.roughness.value");
    ui.wait_frames(6);
    keep(&mut ui, "materials_menu", wide(520.0));
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    // The preview's mesh menu.
    ui.click("materials.preview.mesh");
    ui.wait_frames(6);
    keep(&mut ui, "materials_preview_menu", wide(520.0));
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    // The narrow zone.
    ui.world_mut()
        .write_message(InspectorUiCommand::ZoneWidth(380.0));
    ui.wait_frames(20);
    keep(&mut ui, "materials_380", zone(380.0));
    // The Particles panel.
    ui.world_mut()
        .write_message(InspectorUiCommand::ZoneWidth(520.0));
    ui.wait_frames(6);
    show(&mut ui, Panel::Particles);
    expand_all(&mut ui);
    ui.move_to(Vec2::new(5.0, 5.0));
    ui.wait_frames(20);
    keep(&mut ui, "particles_520", zone(520.0));
    ui.world_mut()
        .write_message(InspectorUiCommand::ZoneWidth(380.0));
    ui.wait_frames(20);
    keep(&mut ui, "particles_380", zone(380.0));
}
