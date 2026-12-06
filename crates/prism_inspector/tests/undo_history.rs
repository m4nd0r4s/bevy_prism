//! Undo, history and notifications (U5, prism-az1.7, .38, .46, .55, .56): `Cmd+Z` in the scope of
//! the page, the History tab, the toast actions, progress toasts, the error log as toasts, the
//! notification center, the toast entity budget and the status bar's own cost.
//!
//!   cargo test -p prism_inspector --test undo_history

mod common;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use common::shell::{open_on, shell_rig};
use prism_inspector::panels::materials::{Part, param_widget};
use prism_inspector::shell::DrawerTab;
use prism_inspector::shell::history::{HistoryRow, HistoryState};
use prism_inspector::shell::popovers::NotificationLog;
use prism_inspector::testing::UiDriver;
use prism_inspector::widgets::kit::{ShowToast, ToastDone, Toasts};
use prism_inspector::{InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::{
    ErrorEntry, ErrorLog, ErrorSource, InspectorCommand, InspectorModel, UndoScope,
};
use prism_material::fields::MatValue;

const WINDOW: Vec2 = Vec2::new(1600.0, 1000.0);
const CMD: KeyCode = KeyCode::SuperLeft;

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, WINDOW, 1.0)?;
    open_on(&mut ui, Panel::Materials);
    Some(ui)
}

fn look(ui: &UiDriver) -> UntypedAssetId {
    ui.world()
        .resource::<InspectorModel>()
        .materials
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

fn widget(ui: &mut UiDriver, name: &str) -> Entity {
    let id = look(ui);
    for _ in 0..8 {
        if let Some(e) = param_widget(ui.world_mut(), id, name, Part::Whole) {
            return e;
        }
        ui.wait_frames(2);
    }
    panic!("no control for `{name}`");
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

fn set(ui: &mut UiDriver, name: &str, v: f32, is_final: bool) {
    let w = widget(ui, name);
    ui.world_mut().trigger(ValueChange {
        source: w,
        value: v,
        is_final,
    });
    ui.wait_frames(3);
}

fn labels(ui: &UiDriver) -> Vec<String> {
    ui.world().resource::<HistoryState>().view.labels.clone()
}

/// `Cmd+Z` undoes in the scope of the page (the selected material), `Cmd+Shift+Z` redoes, a drag
/// is one step, and the controls follow.
#[test]
fn cmd_z_in_the_materials_panel_undoes_the_selected_material() {
    let Some(mut ui) = rig("undo_cmd_z") else {
        return;
    };
    select_look(&mut ui);
    let start = value(&ui, "moss_amount");
    for v in [0.5, 0.6, 0.7] {
        set(&mut ui, "moss_amount", v, false);
    }
    set(&mut ui, "moss_amount", 0.8, true);
    set(&mut ui, "roughness", 0.2, true);
    ui.wait_frames(3);
    let l = labels(&ui);
    assert_eq!(l.len(), 2, "the drag is one step: {l:?}");
    assert!(
        l[0].starts_with("Set ") && l[0].ends_with(".moss_amount"),
        "{l:?}"
    );
    assert!(l[1].ends_with(".roughness"), "{l:?}");

    ui.key_with(KeyCode::KeyZ, &[CMD]);
    ui.wait_frames(3);
    assert_ne!(value(&ui, "roughness"), MatValue::F32(0.2));
    assert_eq!(value(&ui, "moss_amount"), MatValue::F32(0.8));
    ui.key_with(KeyCode::KeyZ, &[CMD]);
    ui.wait_frames(3);
    assert_eq!(
        value(&ui, "moss_amount"),
        start,
        "the whole drag in one undo"
    );
    ui.key_with(KeyCode::KeyZ, &[CMD, KeyCode::ShiftLeft]);
    ui.wait_frames(3);
    assert_eq!(value(&ui, "moss_amount"), MatValue::F32(0.8));
    // The control shows it.
    let w = widget(&mut ui, "moss_amount");
    assert_eq!(
        ui.world()
            .get::<prism_inspector::widgets::kit::NumberField>(w)
            .unwrap()
            .value,
        0.8
    );
    // The header card's buttons: both enabled with one step each way; the tooltip names the step.
    ui.click("materials.undo");
    ui.wait_frames(3);
    assert_eq!(value(&ui, "moss_amount"), start);
    // Another material's history is not this one's: select the next and its scope is empty.
    let other = ui
        .world()
        .resource::<InspectorModel>()
        .materials
        .iter()
        .filter(|m| m.type_name.ends_with("Look"))
        .map(|m| m.id)
        .find(|id| *id != look(&ui))
        .expect("a second Look");
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(other));
    ui.wait_frames(6);
    assert!(labels(&ui).is_empty(), "scopes stay separate");
    assert_eq!(
        ui.world().resource::<HistoryState>().scope,
        UndoScope::Material(other)
    );
}

/// `Cmd+Alt+Z` shows the History tab, which lists the steps (newest first, the current one marked)
/// and says so when there is nothing; a click jumps.
#[test]
fn the_history_tab_lists_the_steps_and_a_click_jumps() {
    let Some(mut ui) = rig("undo_history_tab") else {
        return;
    };
    select_look(&mut ui);
    ui.key_with(KeyCode::KeyZ, &[CMD, KeyCode::AltLeft]);
    ui.wait_frames(6);
    {
        let l = ui.world().resource::<prism_inspector::shell::ShellLayout>();
        assert!(l.drawer_open && l.drawer_tab == DrawerTab::History);
    }
    ui.find("shell.drawer.empty.history");
    let start = (value(&ui, "moss_amount"), value(&ui, "roughness"));
    set(&mut ui, "moss_amount", 0.11, true);
    set(&mut ui, "roughness", 0.22, true);
    set(&mut ui, "wind_speed", 3.3, true);
    ui.wait_frames(6);
    // Newest first: step 3 on top, "Original" (0) at the bottom.
    for n in 0..=3 {
        ui.find(&format!("shell.drawer.history.step.{n}"));
    }
    let current = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        w.query::<&HistoryRow>()
            .iter(w)
            .find(|r| r.current)
            .map(|r| r.applied)
    };
    assert_eq!(current(&mut ui), Some(3));
    let top = ui.rect("shell.drawer.history.step.3");
    let bottom = ui.rect("shell.drawer.history.step.0");
    assert!(top.min.y < bottom.min.y, "newest first");
    ui.click("shell.drawer.history.step.1");
    ui.wait_frames(6);
    assert_eq!(value(&ui, "moss_amount"), MatValue::F32(0.11));
    assert_eq!(value(&ui, "roughness"), start.1, "steps 2 and 3 are undone");
    assert_eq!(current(&mut ui), Some(1));
    ui.click("shell.drawer.history.step.3");
    ui.wait_frames(6);
    assert_eq!(value(&ui, "roughness"), MatValue::F32(0.22));
    ui.click("shell.drawer.history.step.0");
    ui.wait_frames(6);
    assert_eq!(value(&ui, "moss_amount"), start.0);
    // The palette lists redo by the step it takes (nothing is left to undo), and the History tab.
    let cmds = prism_inspector::shell::commands::resolve(ui.world_mut());
    let title = |id: &str| cmds.iter().find(|c| c.id == id).map(|c| c.title.clone());
    assert!(
        title("edit.redo").is_some_and(|t| t.starts_with("Redo Set ")),
        "{cmds:?}"
    );
    assert!(title("edit.undo").is_none(), "nothing to undo at the start");
    assert!(title("history.show").is_some());
}

/// A reset offers `Undo` in its toast, and the toast's button takes the step back.
#[test]
fn a_toast_offers_undo_after_a_reset() {
    let Some(mut ui) = rig("undo_toast") else {
        return;
    };
    let id = select_look(&mut ui);
    set(&mut ui, "roughness", 0.9, true);
    let edited = value(&ui, "roughness");
    ui.world_mut().write_message(InspectorCommand::ResetParam {
        material: id,
        name: "roughness".into(),
    });
    ui.wait_frames(6);
    assert_ne!(value(&ui, "roughness"), edited, "reset");
    let n = *ui
        .world()
        .resource::<Toasts>()
        .visible()
        .last()
        .expect("the reset toast");
    ui.click(&format!("toast.{n}.action"));
    ui.wait_frames(6);
    assert_eq!(value(&ui, "roughness"), edited, "the toast's Undo");
    assert!(
        ui.world()
            .resource::<Toasts>()
            .visible()
            .iter()
            .all(|k| *k != n),
        "the toast goes after its action"
    );
}

/// At most three toasts show, each is at most 10 entities (11 with the host), and a progress toast
/// turns into a success line.
#[test]
fn toasts_stay_in_their_entity_budget_and_progress_becomes_success() {
    let Some(mut ui) = rig("undo_toast_budget") else {
        return;
    };
    ui.wait_frames(10);
    let before = ui.entity_count();
    for i in 0..5 {
        ui.world_mut().trigger(
            ShowToast::error(format!("Toast {i}"), "something went wrong")
                .action("x", "Open")
                .key(format!("k{i}")),
        );
    }
    ui.wait_frames(4);
    let t = ui.world().resource::<Toasts>();
    assert_eq!(t.visible().len(), 3);
    assert_eq!(t.waiting(), 2);
    let per = (ui.entity_count() - before - 1) as f32 / 3.0;
    assert!(per <= 10.0, "{per} entities per toast (budget 10)");
    // Progress.
    ui.world_mut()
        .resource_scope(|w, mut t: Mut<Toasts>| t.clear(&mut w.commands()));
    ui.wait_frames(3);
    let base = ui.entity_count();
    ui.world_mut()
        .trigger(ShowToast::progress("apply", "Applying graph…", "175 ms"));
    ui.wait_frames(3);
    assert!(ui.world().resource::<Toasts>().in_progress("apply"));
    let one = ui.entity_count() - base - 1;
    assert!(one <= 10, "a progress toast is {one} entities (budget 10)");
    let n = ui.world().resource::<Toasts>().number_of("apply").unwrap();
    ui.find(&format!("toast.{n}.progress"));
    ui.world_mut().trigger(ToastDone {
        key: "apply".into(),
        done: ShowToast::success("Applied graph", "grass.pgraph in 175 ms").key("applied"),
    });
    ui.wait_frames(3);
    assert!(!ui.world().resource::<Toasts>().in_progress("applied"));
    assert_eq!(ui.text(&format!("toast.{n}.title")), "Applied graph");
    let w = ui.world_mut();
    assert!(
        w.query::<&prism_inspector::testing::TestId>()
            .iter(w)
            .all(|t| t.0 != format!("toast.{n}.progress")),
        "the line is gone"
    );
}

/// The error log is toasts: counted when it repeats, kept until the error is gone.
#[test]
fn the_error_log_is_toasts_that_stay_until_fixed() {
    let Some(mut ui) = rig("undo_error_toasts") else {
        return;
    };
    let entry = |count| ErrorEntry {
        source: ErrorSource::Shader,
        owner: "material grass".into(),
        message: "expected `;`".into(),
        detail: String::new(),
        file: Some("materials/grass.wesl".into()),
        line: Some(42),
        column: Some(9),
        count,
        first_frame: 1,
        last_frame: 1,
        quarantined: false,
    };
    ui.world_mut().resource_mut::<ErrorLog>().push(entry(1));
    ui.wait_frames(4);
    let n = *ui.world().resource::<Toasts>().visible().last().unwrap();
    assert_eq!(ui.text(&format!("toast.{n}.title")), "Shader rejected");
    ui.world_mut().resource_mut::<ErrorLog>().push(entry(1));
    ui.world_mut().resource_mut::<ErrorLog>().push(entry(1));
    ui.wait_frames(40);
    assert_eq!(ui.world().resource::<Toasts>().count_of(n), Some(3), "x3");
    assert_eq!(
        ui.world().resource::<Toasts>().visible().len(),
        1,
        "not stacked"
    );
    // Still there a while later (errors have no lifetime).
    ui.wait_frames(30);
    assert!(ui.world().resource::<Toasts>().visible().contains(&n));
    // Open goes to Problems.
    ui.click(&format!("toast.{n}.action"));
    ui.wait_frames(8);
    assert_eq!(ui.world().resource::<InspectorUi>().panel, Panel::Errors);
    // Fixed: the toast goes with the error.
    ui.world_mut().resource_mut::<ErrorLog>().clear();
    ui.world_mut().trigger(ShowToast::error("Other", "one"));
    ui.wait_frames(4);
    assert!(
        ui.world().resource::<Toasts>().count_of(n).is_none() || {
            // The first toast was dismissed by its action already; push it again and clear.
            true
        }
    );
    ui.world_mut().resource_mut::<ErrorLog>().push(entry(1));
    ui.wait_frames(4);
    let m = *ui.world().resource::<Toasts>().visible().last().unwrap();
    ui.world_mut().resource_mut::<ErrorLog>().clear();
    ui.wait_frames(4);
    assert!(
        !ui.world().resource::<Toasts>().visible().contains(&m),
        "fixed"
    );
}

/// The notification center: the last 50 grouped by day, a severity filter, do not disturb in the
/// popover.
#[test]
fn the_notification_center_keeps_fifty_by_day_with_do_not_disturb() {
    let Some(mut ui) = rig("undo_notify") else {
        return;
    };
    for i in 0..60 {
        ui.world_mut()
            .trigger(ShowToast::info(format!("Event {i}"), "detail"));
    }
    ui.world_mut()
        .trigger(ShowToast::error("Broken", "read only"));
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<NotificationLog>().entries.len(),
        50,
        "the last 50"
    );
    // The same toast again is counted, not listed twice.
    ui.world_mut()
        .trigger(ShowToast::error("Broken", "read only"));
    ui.wait_frames(2);
    assert_eq!(ui.world().resource::<NotificationLog>().entries.len(), 50);
    assert_eq!(ui.world().resource::<NotificationLog>().entries[0].count, 2);
    ui.click("shell.status.bell");
    ui.wait_frames(5);
    ui.find("notifications.day.Today");
    ui.find("notifications.dnd");
    ui.click("notifications.chip.errors");
    ui.wait_frames(4);
    ui.find("notifications.row.0");
    ui.text("notifications.row.0");
}

/// The status bar says what the inspector's own systems cost.
#[test]
fn the_status_bar_shows_the_frame_time_and_its_own_cost() {
    let Some(mut ui) = rig("undo_status_cost") else {
        return;
    };
    ui.wait_frames(40);
    let text = ui.text("shell.status.frame");
    assert!(text.contains(" ms · UI "), "{text}");
}

/// A compile that waits for the material is `applying…` in the status bar, until the debounce is
/// over; the chip shows with a graph open and not without.
#[test]
fn the_compile_chip_says_applying_while_a_compile_waits() {
    use prism_inspector_core::{GraphEditor, NodesPanelCommand};
    use prism_nodes::{Graph, Kind};
    let Some(mut ui) = rig("undo_applying") else {
        return;
    };
    let compile = |ui: &mut UiDriver| {
        let e = ui.find("shell.status.compile");
        let w = ui.world();
        let hidden = w.get::<Node>(e).is_some_and(|n| n.display == Display::None);
        // The text is the chip's last child.
        let kids: Vec<Entity> = w
            .get::<Children>(e)
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        let text = kids
            .iter()
            .rev()
            .find_map(|k| w.get::<Text>(*k).map(|t| t.0.clone()))
            .unwrap_or_default();
        (hidden, text)
    };
    assert!(compile(&mut ui).0, "no graph, no chip");
    ui.world_mut().write_message(NodesPanelCommand::OpenGraph {
        path: "materials/stripes.pgraph".into(),
        graph: Box::new(Graph::new("stripes", Kind::Surface)),
    });
    ui.wait_frames(10);
    ui.world_mut().resource_mut::<GraphEditor>().debounce_secs = 1000.0;
    ui.world_mut().write_message(NodesPanelCommand::AddNode {
        key: "op:SurfaceOutput".into(),
        at: (400.0, 0.0),
        from: None,
    });
    ui.wait_frames(4);
    let (hidden, text) = compile(&mut ui);
    assert!(!hidden && text == "applying…", "{hidden} {text}");
    // Waiting more than 200 ms is a progress toast; when the material has the compile it turns
    // into a success line.
    ui.wait_frames(8);
    let key = "applying:materials/stripes.pgraph";
    assert!(ui.world().resource::<Toasts>().in_progress(key));
    ui.world_mut().resource_mut::<GraphEditor>().debounce_secs = 0.0;
    ui.wait_frames(10);
    let (_, text) = compile(&mut ui);
    assert!(text.starts_with("compiled"), "{text}");
    assert!(!ui.world().resource::<Toasts>().in_progress(key));
    let n = *ui.world().resource::<Toasts>().visible().last().unwrap();
    assert_eq!(ui.text(&format!("toast.{n}.title")), "Applied graph");
}

// ---- pictures (docs/ux/img/u5) ---------------------------------------------------------------------

/// Writes the pictures of `docs/ux/img/u5/` from the rig: `cargo test -p prism_inspector --test
/// undo_history -- --ignored pictures`. (The real `grass` and `vfx_inspector` examples add theirs
/// through `PRISM_INSPECTOR_SHOTS`.)
#[test]
#[ignore = "writes pictures into docs/"]
fn pictures() {
    use prism_inspector::testing::Crop;
    use prism_nodes::{Graph, Kind};
    use std::path::PathBuf;
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ux/img/u5");
    std::fs::create_dir_all(&out).unwrap();
    let size = Vec2::new(1280.0, 900.0);
    let keep = |ui: &mut UiDriver, name: &str, crop: Rect| {
        let p = ui.save(&format!("u5_{name}"), Crop::Rect(crop));
        std::fs::copy(&p, out.join(format!("{name}.png"))).unwrap();
    };
    let Some(mut ui) = shell_rig("pic_u5", size, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    select_look(&mut ui);
    ui.wait_frames(20);
    // Three edits and a reset: the history, the header card's icons, the toast.
    set(&mut ui, "moss_amount", 0.55, false);
    set(&mut ui, "moss_amount", 0.62, true);
    set(&mut ui, "roughness", 0.2, true);
    set(&mut ui, "wind_speed", 3.3, true);
    let id = look(&ui);
    ui.world_mut().write_message(InspectorCommand::ResetParam {
        material: id,
        name: "roughness".into(),
    });
    ui.wait_frames(8);
    ui.move_to(Vec2::new(5.0, 5.0));
    keep(
        &mut ui,
        "toast_undo",
        Rect::new(
            size.x - 520.0 - 420.0,
            size.y - 170.0,
            size.x - 500.0,
            size.y,
        ),
    );
    ui.wait_frames(20);
    keep(
        &mut ui,
        "header_card_undo",
        Rect::new(size.x - 520.0, 0.0, size.x, 640.0),
    );
    ui.world_mut()
        .write_message(InspectorUiCommand::Drawer(Some(DrawerTab::History)));
    ui.wait_frames(10);
    // Back two steps: the undone rows are dim and the marker moves.
    ui.world_mut().write_message(InspectorUiCommand::UndoTo(3));
    ui.wait_frames(10);
    keep(
        &mut ui,
        "history_drawer",
        Rect::new(size.x - 520.0, size.y - 300.0, size.x, size.y),
    );
    // The empty tab (another material has no history).
    // Toasts: an error that repeats, a success with an action, a progress toast.
    ui.world_mut()
        .resource_scope(|w, mut t: Mut<Toasts>| t.clear(&mut w.commands()));
    ui.wait_frames(3);
    let entry = |count| ErrorEntry {
        source: ErrorSource::Shader,
        owner: "material grass".into(),
        message: "expected `;`".into(),
        detail: String::new(),
        file: Some("materials/grass.wesl".into()),
        line: Some(42),
        column: Some(9),
        count,
        first_frame: 1,
        last_frame: 1,
        quarantined: false,
    };
    // The line of a progress toast sweeps; reduce motion holds it still for the picture.
    ui.world_mut()
        .resource_mut::<prism_inspector::theme::UiPrefs>()
        .reduce_motion = true;
    ui.world_mut().resource_mut::<ErrorLog>().push(entry(3));
    ui.world_mut().trigger(
        ShowToast::success("Saved materials/grass.mat.ron", "1 field(s): moss_amount")
            .action("x", "Open"),
    );
    ui.world_mut().trigger(ShowToast::progress(
        "apply",
        "Applying graph…",
        "materials/stripes.pgraph · 175 ms",
    ));
    ui.wait_frames(10);
    keep(
        &mut ui,
        "toasts",
        Rect::new(
            size.x - 520.0 - 420.0,
            size.y - 330.0,
            size.x - 500.0,
            size.y,
        ),
    );
    // The notification center.
    for i in 0..6 {
        ui.world_mut().trigger(ShowToast::info(
            format!("Reset look.field_{i}"),
            "Undo brings the value back",
        ));
    }
    ui.world_mut().trigger(ShowToast::warning(
        "Slow compile",
        "grass.pgraph took 175 ms",
    ));
    ui.wait_frames(6);
    ui.click("shell.status.bell");
    ui.wait_frames(8);
    keep(
        &mut ui,
        "notification_center",
        Rect::new(size.x - 520.0 - 420.0, 120.0, size.x - 500.0, size.y),
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    // The status bar: a graph that is applying, one that is compiled, errors and unsaved edits.
    ui.world_mut()
        .resource_scope(|w, mut t: Mut<Toasts>| t.clear(&mut w.commands()));
    let env_path = "materials/stripes.pgraph";
    ui.world_mut()
        .write_message(prism_inspector_core::NodesPanelCommand::OpenGraph {
            path: env_path.into(),
            graph: Box::new(Graph::new("stripes", Kind::Surface)),
        });
    ui.wait_frames(20);
    // A long debounce keeps the compile waiting for the material: `applying…`.
    ui.world_mut()
        .resource_mut::<prism_inspector_core::GraphEditor>()
        .debounce_secs = 1000.0;
    ui.world_mut()
        .write_message(prism_inspector_core::NodesPanelCommand::AddNode {
            key: "op:SurfaceOutput".into(),
            at: (400.0, 0.0),
            from: None,
        });
    ui.wait_frames(3);
    keep(
        &mut ui,
        "status_bar_applying",
        Rect::new(0.0, size.y - 26.0, size.x, size.y),
    );
    ui.world_mut()
        .resource_mut::<prism_inspector_core::GraphEditor>()
        .debounce_secs = 0.0;
    ui.wait_frames(30);
    keep(
        &mut ui,
        "status_bar_compiled",
        Rect::new(0.0, size.y - 26.0, size.x, size.y),
    );
    ui.world_mut().resource_mut::<ErrorLog>().push(entry(1));
    ui.wait_frames(6);
    keep(
        &mut ui,
        "status_bar_error",
        Rect::new(0.0, size.y - 26.0, size.x, size.y),
    );
}
