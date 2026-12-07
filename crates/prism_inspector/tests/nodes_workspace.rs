//! The graph workspace (`panels::nodes`, session U7): the Graphs list, the toolbar, the zones and
//! how they resize, the blackboard, the selection inspector, the drawer, the peek and the main
//! preview, driven by the synthetic pointer of `UiDriver` (real `PointerInput` at a display scale).
//!
//!   cargo test -p prism_inspector --test nodes_workspace

mod common;

use bevy::feathers::controls::NumberInputValue;
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use common::workspace::*;
use prism_inspector::panels::nodes::{NodesUi, NodesUiCommand, WsDrawerTab};
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::widgets::NodeCanvas;
use prism_inspector::widgets::node_canvas::controls::NodeControl;
use prism_inspector_core::graph::{
    ControlTarget, GraphEditor, GraphPreviews, NodesPanelCommand, PropertyPart, Target,
};
use prism_inspector_core::{MaterialPreview, PreviewBackground, PreviewLight, PreviewScene};
use prism_nodes::{Lit, Op, Property, Wire};

static FILES: &[(&str, &str)] = &[
    (CHAIN_PATH, CHAIN),
    ("materials/broken.pgraph", BROKEN),
    ("materials/small.pgraph", SMALL),
];

fn rig(name: &str) -> Option<UiDriver> {
    workspace_rig(name, Vec2::new(1400.0, 860.0), 1.0, FILES)
}

fn graph(ui: &UiDriver) -> prism_nodes::Graph {
    ui.world()
        .resource::<GraphEditor>()
        .current()
        .expect("a graph is open")
        .graph
        .clone()
}

fn control(ui: &mut UiDriver, t: ControlTarget) -> Entity {
    let w = ui.world_mut();
    let mut q = w.query::<(Entity, &NodeControl)>();
    q.iter(w)
        .find(|(_, c)| c.target == t)
        .map(|(e, _)| e)
        .unwrap_or_else(|| panic!("no control {t:?}"))
}

fn exists(ui: &mut UiDriver, id: &str) -> bool {
    let w = ui.world_mut();
    let mut q = w.query::<&prism_inspector::testing::TestId>();
    q.iter(w).any(|t| t.0 == id)
}

fn select(ui: &mut UiDriver, nodes: &[&str]) {
    ui.world_mut().write_message(NodesPanelCommand::Select {
        nodes: nodes.iter().map(|s| s.to_string()).collect(),
        extend: false,
    });
    ui.wait_frames(4);
}

fn canvas_rect(ui: &mut UiDriver) -> Rect {
    let e = ui
        .world()
        .resource::<NodesUi>()
        .overlay
        .expect("the workspace")
        .canvas
        .viewport;
    ui.rect_of(e)
}

// ---- the Graphs list, the zones, the peek --------------------------------------------------------

#[test]
fn the_graphs_list_opens_a_graph_a_double_click_opens_the_workspace_and_esc_closes_it() {
    let Some(mut ui) = rig("ws_list") else {
        return;
    };
    open_nodes(&mut ui, 3);
    // Three graphs, in the list of the page (an ItemList, like Materials').
    assert_eq!(ui.world().resource::<NodesUi>().rows.len(), 3);
    assert!(exists(&mut ui, "graphs.list.row.0"));
    assert!(exists(&mut ui, "graphs.list.chip.surface"));
    // A click opens the graph in the editor, not the workspace.
    ui.click("graphs.list.row.2");
    ui.wait_until("the graph opens", 300, |w| {
        w.resource::<GraphEditor>().current().is_some()
    });
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<GraphEditor>().current().unwrap().path,
        "materials/small.pgraph"
    );
    assert!(!ui.world().resource::<NodesUi>().canvas_open);
    // The card of the open graph is under the list.
    assert!(exists(&mut ui, "nodes.card.open"));
    // A double click opens the workspace.
    ui.double_click("graphs.list.row.2");
    ui.wait_frames(10);
    assert!(ui.world().resource::<NodesUi>().canvas_open);
    // The list and the card give way to the preview and the inspector.
    assert!(exists(&mut ui, "nodes.preview"));
    assert!(exists(&mut ui, "nodes.inspector"));
    // `Esc` returns to the scene.
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert!(!ui.world().resource::<NodesUi>().canvas_open);
}

#[test]
fn the_zones_resize_with_a_real_pointer_within_their_limits_and_the_peek_hides_the_workspace() {
    let Some(mut ui) = rig("ws_zones") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    let nodes_ui = |ui: &UiDriver| {
        let u = ui.world().resource::<NodesUi>();
        (u.blackboard_w, u.drawer_h)
    };
    assert_eq!(nodes_ui(&ui), (260.0, 180.0));
    // The blackboard's edge: a drag right widens it by the distance.
    ui.drag_by("nodes.blackboard.handle", Vec2::new(80.0, 0.0));
    ui.wait_frames(3);
    assert!(
        (nodes_ui(&ui).0 - 340.0).abs() < 2.0,
        "blackboard {:?}",
        nodes_ui(&ui)
    );
    let zone = ui.rect("nodes.blackboard");
    assert!((zone.width() - 340.0).abs() < 3.0, "{zone:?}");
    // It stops at its limit.
    ui.drag_by("nodes.blackboard.handle", Vec2::new(400.0, 0.0));
    ui.wait_frames(3);
    assert_eq!(nodes_ui(&ui).0, 420.0);
    // The drawer's edge: a drag up makes it taller.
    ui.drag_by("nodes.drawer.handle", Vec2::new(0.0, -70.0));
    ui.wait_frames(3);
    assert!(
        (nodes_ui(&ui).1 - 250.0).abs() < 2.0,
        "drawer {:?}",
        nodes_ui(&ui)
    );
    // A double click on a handle restores its size.
    ui.double_click("nodes.blackboard.handle");
    ui.wait_frames(3);
    assert_eq!(nodes_ui(&ui).0, 260.0);
    // The peek: `\` held hides the workspace so the scene shows; releasing restores it.
    let root = ui.world().resource::<NodesUi>().overlay.unwrap().root;
    assert_ne!(
        *ui.world().get::<Visibility>(root).unwrap(),
        Visibility::Hidden
    );
    ui.hold(&[KeyCode::Backslash]);
    ui.wait_frames(4);
    assert!(ui.world().resource::<NodesUi>().peeking);
    assert_eq!(
        *ui.world().get::<Visibility>(root).unwrap(),
        Visibility::Hidden
    );
    ui.release_keys(&[KeyCode::Backslash]);
    ui.wait_frames(4);
    assert!(!ui.world().resource::<NodesUi>().peeking);
    assert_ne!(
        *ui.world().get::<Visibility>(root).unwrap(),
        Visibility::Hidden
    );
    // The blackboard and the drawer toggle with their keys and come back where they were.
    ui.key_with(KeyCode::Digit1, &[KeyCode::ShiftLeft]);
    ui.wait_frames(3);
    assert!(!ui.world().resource::<NodesUi>().blackboard_open);
    ui.key_with(KeyCode::Digit1, &[KeyCode::ShiftLeft]);
    ui.wait_frames(3);
    assert!(ui.world().resource::<NodesUi>().blackboard_open);
}

// ---- the blackboard ------------------------------------------------------------------------------

#[test]
fn the_blackboard_lists_the_properties_selects_where_used_and_a_dragged_row_adds_a_property_node() {
    let Some(mut ui) = rig("ws_blackboard") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    // Sections, with the params and the textures open.
    for id in [
        "nodes.blackboard.row.tint",
        "nodes.blackboard.row.gain",
        "nodes.blackboard.row.albedo",
    ] {
        assert!(exists(&mut ui, id), "{id}");
    }
    // Alt-click selects the nodes that use the property.
    ui.hold(&[KeyCode::AltLeft]);
    ui.click("nodes.blackboard.row.tint");
    ui.release_keys(&[KeyCode::AltLeft]);
    ui.wait_frames(3);
    let sel: Vec<String> = ui
        .world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .selection
        .nodes
        .iter()
        .cloned()
        .collect();
    assert_eq!(sel, ["tint"], "the node that reads `tint`");
    // A plain click selects the property: the inspector shows it.
    ui.click("nodes.blackboard.row.gain");
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<NodesUi>().property.as_deref(),
        Some("gain")
    );
    assert!(exists(&mut ui, "nodes.inspector.property.Default"));
    assert!(
        ui.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .selection
            .nodes
            .is_empty(),
        "a property and a node are not selected together"
    );
    // The Unused chip: `gain` and `albedo` have no node.
    ui.click("nodes.blackboard.unused");
    ui.wait_frames(4);
    assert!(!exists(&mut ui, "nodes.blackboard.row.tint"));
    assert!(exists(&mut ui, "nodes.blackboard.row.gain"));
    ui.click("nodes.blackboard.unused");
    ui.wait_frames(4);
    // A drag of a row onto the canvas, with real pointers, adds a Property node where it lands.
    let from = ui.rect("nodes.blackboard.row.gain").center();
    let canvas = canvas_rect(&mut ui);
    let to = canvas.min + Vec2::new(300.0, 300.0);
    let before = graph(&ui).nodes.len();
    ui.drag(from, to);
    ui.wait_frames(4);
    let g = graph(&ui);
    assert_eq!(g.nodes.len(), before + 1, "one node added");
    assert!(
        g.nodes
            .iter()
            .any(|n| matches!(&n.op, Op::Property(p) if p == "gain")),
        "a Property(gain) node: {:?}",
        g.nodes.iter().map(|n| n.op.name()).collect::<Vec<_>>()
    );
    // A row dropped outside the canvas adds nothing.
    let from = ui.rect("nodes.blackboard.row.albedo").center();
    ui.drag(from, Vec2::new(700.0, 840.0));
    ui.wait_frames(4);
    assert_eq!(graph(&ui).nodes.len(), before + 1);
    // `+` adds a property of a kind and selects it.
    ui.click("nodes.blackboard.add");
    ui.wait_frames(3);
    ui.click("menu.add.Param");
    ui.wait_frames(4);
    assert_eq!(graph(&ui).properties.len(), 4);
    assert!(ui.world().resource::<NodesUi>().property.is_some());
}

#[test]
fn the_blackboard_filter_narrows_the_list() {
    let Some(mut ui) = rig("ws_filter") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    ui.click("nodes.blackboard.search");
    ui.type_text("ti");
    ui.wait_frames(6);
    assert!(exists(&mut ui, "nodes.blackboard.row.tint"));
    assert!(!exists(&mut ui, "nodes.blackboard.row.gain"));
}

// ---- the selection inspector ---------------------------------------------------------------------

#[test]
fn the_inspector_follows_the_selection_and_its_controls_edit_the_graph() {
    let Some(mut ui) = rig("ws_inspector") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    // Nothing selected: the graph's settings.
    assert!(exists(&mut ui, "nodes.inspector.cat.surface"));
    assert!(!exists(&mut ui, "nodes.inspector.cat.inputs"));
    // A node: its categories, its inputs.
    select(&mut ui, &["mul"]);
    assert!(exists(&mut ui, "nodes.inspector.cat.node"));
    assert!(exists(&mut ui, "nodes.inspector.cat.inputs"));
    assert!(exists(&mut ui, "nodes.inspector.pin"));
    // The wired input says where it comes from; the constant one is a control.
    assert!(exists(&mut ui, "nodes.inspector.input.a"));
    let b = control(
        &mut ui,
        ControlTarget::Input {
            node: "mul".into(),
            port: "b".into(),
        },
    );
    ui.world_mut().trigger(ValueChange {
        source: b,
        value: 3.5f32,
        is_final: true,
    });
    ui.wait_frames(3);
    let g = graph(&ui);
    assert_eq!(
        g.node("mul")
            .unwrap()
            .inputs
            .get("b")
            .map(|p| p.wire.clone()),
        Some(Wire::Const(Lit::F32(3.5))),
        "the inspector's number edited the graph"
    );
    // "→ param" promotes the constant.
    ui.click("nodes.inspector.input.b.promote");
    ui.wait_frames(4);
    assert!(
        graph(&ui).properties.len() == 4,
        "promoted: {:?}",
        graph(&ui)
            .properties
            .iter()
            .map(|p| p.name().to_string())
            .collect::<Vec<_>>()
    );
    // Several nodes: the shared actions.
    select(&mut ui, &["mul", "tint"]);
    assert!(exists(&mut ui, "nodes.inspector.multi.group"));
    ui.click("nodes.inspector.multi.group");
    ui.wait_frames(4);
    assert_eq!(graph(&ui).groups.len(), 1, "grouped from the inspector");
    // A wire: its type and its ends.
    ui.world_mut()
        .write_message(NodesPanelCommand::SelectWires {
            wires: vec![Target::new("out", "base_color")],
            extend: false,
        });
    ui.wait_frames(4);
    assert!(exists(&mut ui, "nodes.inspector.wire.0.type"));
    assert!(exists(&mut ui, "nodes.inspector.wire.delete"));
    // The Graph tab shows the settings even with a node selected; a setting edits the graph.
    select(&mut ui, &["mul"]);
    ui.click("nodes.inspector.tab.graph");
    ui.wait_frames(4);
    assert!(exists(&mut ui, "nodes.inspector.cat.surface"));
    let ds = control(
        &mut ui,
        ControlTarget::Setting {
            part: prism_inspector_core::graph::SettingsPart::DoubleSided,
        },
    );
    ui.world_mut().trigger(ValueChange {
        source: ds,
        value: true,
        is_final: true,
    });
    ui.wait_frames(3);
    assert!(graph(&ui).settings.double_sided);
}

#[test]
fn a_property_of_the_blackboard_is_edited_and_deleted_in_the_inspector() {
    let Some(mut ui) = rig("ws_property") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    // A double click on the row puts the cursor in the name field of the inspector (a rename).
    let r = ui.rect("nodes.blackboard.row.gain");
    ui.double_click_at(Vec2::new(r.min.x + 50.0, r.center().y));
    ui.wait_frames(8);
    let name_field = control(
        &mut ui,
        ControlTarget::PropName {
            name: "gain".into(),
        },
    );
    assert_eq!(
        ui.world().resource::<bevy::input_focus::InputFocus>().get(),
        Some(name_field),
        "a double click renames: the name field has the focus"
    );
    let d = control(
        &mut ui,
        ControlTarget::Prop {
            name: "gain".into(),
            part: PropertyPart::Default,
        },
    );
    ui.world_mut().trigger(ValueChange {
        source: d,
        value: 1.75f32,
        is_final: true,
    });
    ui.wait_frames(3);
    assert!(matches!(
        graph(&ui).property("gain"),
        Some(Property::Param { default: Lit::F32(x), .. }) if *x == 1.75
    ));
    // The blackboard's own row follows (its control is the same default).
    ui.wait_frames(20);
    let rows = {
        let w = ui.world_mut();
        let mut q = w.query::<(Entity, &NodeControl, &NumberInputValue)>();
        // (Not the one the test edited with a synthetic `ValueChange`: the widget itself was never
        // dragged, so it holds what it had. The other one follows the model.)
        q.iter(w)
            .filter(|(e, c, _)| {
                *e != d
                    && matches!(&c.target, ControlTarget::Prop { name, part: PropertyPart::Default } if name == "gain")
            })
            .map(|(_, _, v)| *v)
            .collect::<Vec<_>>()
    };
    assert!(
        rows.iter()
            .all(|v| matches!(v, NumberInputValue::F32(x) if *x == 1.75)),
        "every control of the default shows the model's value: {rows:?}"
    );
    // Delete: used by nothing, no toast; the row goes.
    ui.click("nodes.inspector.property.delete");
    ui.wait_frames(5);
    assert!(graph(&ui).property("gain").is_none());
    assert!(!exists(&mut ui, "nodes.blackboard.row.gain"));
}

// ---- the drawer ----------------------------------------------------------------------------------

#[test]
fn the_drawer_lists_a_problem_with_a_button_that_selects_the_node_and_a_code_tab_that_marks_lines()
{
    let Some(mut ui) = rig("ws_drawer") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph_with_error(&mut ui, "materials/broken.pgraph");
    open_workspace(&mut ui);
    ui.wait_frames(10);
    assert!(exists(&mut ui, "nodes.drawer.problem.0"));
    assert!(exists(&mut ui, "nodes.drawer.problem.0.select"));
    ui.click("nodes.drawer.problem.0.select");
    ui.wait_frames(4);
    let sel: Vec<String> = ui
        .world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .selection
        .nodes
        .iter()
        .cloned()
        .collect();
    assert_eq!(sel, ["out"]);
    // Fix the type through the model: the list follows the graph.
    ui.world_mut().write_message(NodesPanelCommand::SetConst {
        node: "out".into(),
        port: Some("roughness".into()),
        value: Lit::F32(0.4),
        is_final: true,
    });
    ui.wait_frames(8);
    assert!(!exists(&mut ui, "nodes.drawer.problem.0"));
    // "Show code" in the inspector opens the Code tab and marks the node's lines.
    ui.click("nodes.inspector.code");
    ui.wait_frames(6);
    assert_eq!(
        ui.world().resource::<NodesUi>().drawer_tab,
        WsDrawerTab::Code
    );
    let (rows, bars) = {
        let w = ui.world_mut();
        let mut q = w.query::<(
            &prism_inspector::widgets::VirtualTable,
            &prism_inspector::widgets::VirtualTableData,
            &prism_inspector::panels::nodes::CodeTable,
        )>();
        let (t, d, _) = q.iter(w).next().expect("the Code tab is a virtual table");
        (t.rows, d.cells.iter().filter(|c| c[0] == "▌").count())
    };
    assert!(rows > 5, "the generated module is listed ({rows} lines)");
    assert!(bars > 0, "the selected node's lines are marked");
    // The History tab lists the edit and a click on "Original" jumps back (one undo-to).
    ui.click("nodes.drawer.tab.history");
    ui.wait_frames(6);
    assert!(exists(&mut ui, "nodes.drawer.history.step.1"));
    ui.click("nodes.drawer.history.step.0");
    ui.wait_frames(8);
    let g = graph(&ui);
    assert!(
        !matches!(
            g.node("out")
                .unwrap()
                .inputs
                .get("roughness")
                .map(|p| p.wire.clone()),
            Some(Wire::Const(Lit::F32(_)))
        ),
        "jumped back to the original"
    );
}

fn open_graph_with_error(ui: &mut UiDriver, path: &str) {
    ui.world_mut().write_message(NodesPanelCommand::Open {
        path: path.to_string(),
    });
    ui.wait_until("the graph opens", 300, |w| {
        w.resource::<GraphEditor>().current().is_some()
    });
    ui.wait_frames(4);
}

// ---- the main preview ------------------------------------------------------------------------

#[test]
fn the_light_fields_follow_a_drag_every_frame_and_the_orbit_drag_moves_the_camera() {
    let Some(mut ui) = rig("ws_preview_drag") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    ui.wait_frames(10);
    // prism-az1.79: the value of the field changes while the pointer is still down (the old
    // sliders showed it only after a tab switch).
    let light = |ui: &UiDriver| ui.world().resource::<GraphPreviews>().light;
    let before = light(&ui);
    let r = ui.rect("nodes.preview.light.azimuth");
    ui.drag_hold(r.center(), r.center() + Vec2::new(40.0, 0.0));
    ui.wait_frames(2);
    let during = light(&ui);
    assert!(
        during.x > before.x + 5.0,
        "the model moved while the pointer is down: {before:?} -> {during:?}"
    );
    let shown = ui.text("nodes.preview.light.azimuth");
    assert!(
        shown.contains(&format!("{:.0}", during.x)),
        "the field shows {during:?} while dragging, not {shown:?}"
    );
    ui.release(bevy::picking::pointer::PointerButton::Primary);
    ui.wait_frames(3);
    // The orbit: a drag on the picture moves the camera around the mesh.
    let o0 = ui.world().resource::<MaterialPreview>().orbit;
    let r = ui.rect("nodes.preview.box");
    ui.drag_hold(r.center(), r.center() + Vec2::new(30.0, -20.0));
    ui.wait_frames(2);
    let o1 = ui.world().resource::<MaterialPreview>().orbit;
    assert!(
        (o1 - o0).length() > 0.1,
        "the camera moved while dragging: {o0:?} -> {o1:?}"
    );
    ui.release(bevy::picking::pointer::PointerButton::Primary);
    // The wheel dollies.
    let d0 = ui.world().resource::<MaterialPreview>().distance;
    ui.wheel("nodes.preview.box", 2.0);
    ui.wait_frames(2);
    assert!(ui.world().resource::<MaterialPreview>().distance < d0);
}

#[test]
fn the_main_preview_renders_on_demand_and_keeps_the_mesh_light_and_background_in_the_file() {
    let Some(mut ui) = rig("ws_preview_state") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    ui.wait_frames(10);
    // On demand: the camera is off once 24 frames have passed with nothing changing, and on while
    // the preview is orbited.
    let camera_on = |ui: &UiDriver| {
        let mp = ui.world().resource::<MaterialPreview>();
        mp.camera()
            .and_then(|c| ui.world().get::<Camera>(c))
            .is_some_and(|c| c.is_active)
    };
    ui.wait_frames(40);
    assert!(!camera_on(&ui), "idle: the camera is off");
    ui.world_mut()
        .write_message(prism_inspector_core::InspectorCommand::PreviewOrbit {
            yaw: 0.4,
            pitch: 0.2,
        });
    ui.wait_frames(2);
    assert!(camera_on(&ui), "a change wakes it");
    ui.wait_frames(40);
    assert!(!camera_on(&ui), "and it goes back to sleep");
    // The chips: mesh, light and background through their menus (real clicks).
    ui.click("nodes.preview.mesh");
    ui.wait_frames(3);
    ui.click("menu.mesh.1");
    ui.wait_frames(4);
    ui.click("nodes.preview.lighting");
    ui.wait_frames(3);
    ui.click("menu.light.2");
    ui.wait_frames(4);
    ui.click("nodes.preview.background");
    ui.wait_frames(3);
    ui.click("menu.bg.2");
    ui.wait_frames(6);
    {
        let mp = ui.world().resource::<MaterialPreview>();
        assert_eq!(mp.scene, PreviewScene::Cube);
        assert_eq!(mp.light, PreviewLight::Rim);
        assert_eq!(mp.background, PreviewBackground::Checker);
    }
    // The graph remembers them: the next save writes them (M5).
    let main = ui
        .world()
        .resource::<GraphPreviews>()
        .main("materials/small.pgraph");
    assert_eq!(main.mesh, Some(PreviewScene::Cube));
    assert_eq!(main.lighting, Some(PreviewLight::Rim));
    assert_eq!(main.background, Some(PreviewBackground::Checker));
    let mut g = graph(&ui);
    ui.world()
        .resource::<GraphPreviews>()
        .export_looks("materials/small.pgraph", &mut g);
    let p = g.preview.clone().expect("the graph has a preview state");
    assert_eq!(
        (
            p.mesh.as_deref(),
            p.lighting.as_deref(),
            p.background.as_deref()
        ),
        (Some("Cube"), Some("Rim"), Some("Checker"))
    );
    // Pin a node: the preview says so and the choice is kept too.
    select(&mut ui, &["mul"]);
    ui.click("nodes.inspector.pin");
    ui.wait_frames(6);
    assert_eq!(
        ui.world()
            .resource::<GraphPreviews>()
            .sphere_node
            .as_deref(),
        Some("mul")
    );
    assert_eq!(
        ui.world()
            .resource::<GraphPreviews>()
            .main("materials/small.pgraph")
            .pin
            .as_deref(),
        Some("mul")
    );
    assert_eq!(ui.text("nodes.preview.caption"), "node `mul`");
}

/// The share of the main preview's box that shows the mesh: pixels that differ from the corner's
/// (the background). A viewport whose image was resized and not drawn into again is empty, and the
/// box's own dark fill shows through it.
fn preview_lit(ui: &mut UiDriver) -> f32 {
    let img = ui.crop(Crop::Id("nodes.preview.box", 0.0));
    let bg = img.pixel(img.width / 2, 12);
    let lit = (0..img.height)
        .flat_map(|y| (0..img.width).map(move |x| (x, y)))
        .filter(|(x, y)| {
            let p = img.pixel(*x, *y);
            (0..3).any(|c| p[c].abs_diff(bg[c]) > 12)
        })
        .count();
    lit as f32 / (img.width * img.height) as f32
}

/// prism-az1.101 (the author's hand check): resizing the main preview turned it black, and it came
/// back only after a few clicks on it. The picture is an image the viewport node resizes whenever
/// its layout changes (the image is then empty), and the on-demand camera was asleep: a resize is a
/// change, and wakes it.
#[test]
fn the_main_preview_is_not_black_after_it_is_resized() {
    let Some(mut ui) = rig("ws_preview_resize") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    ui.wait_frames(60);
    let camera_on = |ui: &UiDriver| {
        let mp = ui.world().resource::<MaterialPreview>();
        mp.camera()
            .and_then(|c| ui.world().get::<Camera>(c))
            .is_some_and(|c| c.is_active)
    };
    assert!(!camera_on(&ui), "idle: the camera is off");
    let before = preview_lit(&mut ui);
    assert!(before > 0.1, "the preview shows the mesh: {before:.2} lit");
    // The size chip: small, medium, large (the box is 180, 240 and 320 px).
    for _ in 0..3 {
        ui.click("nodes.preview.size");
        // Long enough for the on-demand camera to go back to sleep (24 frames) twice over.
        ui.wait_frames(60);
        let lit = preview_lit(&mut ui);
        assert!(lit > 0.1, "after the size changed: {lit:.2} lit");
        assert!(!camera_on(&ui), "and it sleeps again");
    }
    // The zone: a wider and a narrower one move and re-lay the box out.
    for width in [720.0, 420.0, 520.0] {
        ui.world_mut()
            .write_message(prism_inspector::InspectorUiCommand::ZoneWidth(width));
        ui.wait_frames(60);
        let lit = preview_lit(&mut ui);
        assert!(lit > 0.1, "after the zone is {width} px: {lit:.2} lit");
        assert!(!camera_on(&ui), "and it sleeps again");
    }
}

// ---- the toolbar ---------------------------------------------------------------------------------

#[test]
fn the_toolbar_saves_undoes_pauses_and_toggles_the_view() {
    let Some(mut ui) = rig("ws_toolbar") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, "materials/small.pgraph");
    open_workspace(&mut ui);
    // An edit, then undo and redo from the toolbar.
    ui.world_mut().write_message(NodesPanelCommand::SetConst {
        node: "mul".into(),
        port: Some("b".into()),
        value: Lit::F32(9.0),
        is_final: true,
    });
    ui.wait_frames(5);
    assert!(
        ui.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .dirty()
    );
    ui.click("nodes.tb.undo");
    ui.wait_frames(5);
    assert_eq!(
        graph(&ui)
            .node("mul")
            .unwrap()
            .inputs
            .get("b")
            .map(|p| p.wire.clone()),
        Some(Wire::Const(Lit::F32(2.0)))
    );
    ui.click("nodes.tb.redo");
    ui.wait_frames(5);
    assert_eq!(
        graph(&ui)
            .node("mul")
            .unwrap()
            .inputs
            .get("b")
            .map(|p| p.wire.clone()),
        Some(Wire::Const(Lit::F32(9.0)))
    );
    // Pause compile is a toggle.
    ui.click("nodes.tb.pause");
    ui.wait_frames(3);
    assert!(ui.world().resource::<GraphEditor>().paused);
    ui.click("nodes.tb.pause");
    ui.wait_frames(3);
    assert!(!ui.world().resource::<GraphEditor>().paused);
    // Previews: the switch of the thumbnails.
    let on = ui.world().resource::<GraphPreviews>().enabled;
    ui.click("nodes.tb.previews");
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<GraphPreviews>().enabled, !on);
    // The minimap's mode cycles on the canvas.
    let mode = |ui: &UiDriver| {
        let v = ui
            .world()
            .resource::<NodesUi>()
            .overlay
            .unwrap()
            .canvas
            .viewport;
        ui.world().get::<NodeCanvas>(v).unwrap().minimap.mode
    };
    let m0 = mode(&ui);
    ui.click("nodes.tb.minimap");
    ui.wait_frames(3);
    assert_ne!(mode(&ui), m0);
    // The view menu: overlay mode hides the blackboard and the drawer.
    ui.click("nodes.tb.view");
    ui.wait_frames(3);
    ui.click("menu.mode.overlay");
    ui.wait_frames(5);
    let root = ui.world().resource::<NodesUi>().overlay.unwrap().root;
    let n = ui.world().get::<Node>(root).unwrap();
    assert_eq!(
        n.left,
        Val::Px(prism_inspector::panels::nodes::workspace::INSET)
    );
    let bb = ui.world().resource::<NodesUi>().overlay.unwrap().blackboard;
    assert_eq!(ui.world().get::<Node>(bb).unwrap().display, Display::None);
    // Close.
    ui.click("nodes.tb.close");
    ui.wait_frames(3);
    assert!(!ui.world().resource::<NodesUi>().canvas_open);
    let _ = Activate { entity: root };
}

// ---- every node is drawn ------------------------------------------------------------------------

/// The ids of the nodes that have a box entity now, with the box's rectangle on the screen.
fn drawn_nodes(ui: &mut UiDriver) -> Vec<(String, Rect)> {
    let ids: Vec<(Entity, String)> = {
        let w = ui.world_mut();
        let mut q = w.query::<(Entity, &prism_inspector::widgets::node_canvas::NodeView)>();
        q.iter(w).map(|(e, n)| (e, n.id.clone())).collect()
    };
    let mut out = Vec::new();
    for (e, id) in ids {
        let hidden = ui
            .world()
            .get::<Visibility>(e)
            .is_some_and(|v| *v == Visibility::Hidden);
        let r = ui.rect_of(e);
        if !hidden && r.width() > 1.0 && r.height() > 1.0 {
            out.push((id, r));
        }
    }
    out
}

/// Every node of the texture chain is a box on the screen, inside the canvas, with a margin: at the
/// first open (no saved view: the graph is fitted), when each one is the selection, and after the
/// canvas was closed and opened again.
#[test]
fn every_node_of_the_texture_chain_is_drawn_inside_the_canvas_at_fit() {
    // (A wide window: the tidied chain is 2,720 units long and the canvas stops at a zoom of 0.25.)
    let Some(mut ui) = workspace_rig("ws_every_node", Vec2::new(1800.0, 860.0), 1.0, FILES) else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, CHAIN_PATH);
    let all: Vec<String> = graph(&ui).nodes.iter().map(|n| n.id.clone()).collect();
    assert_eq!(all.len(), 13);
    let check = |ui: &mut UiDriver, what: &str| {
        ui.wait_frames(12);
        let c = canvas_rect(ui);
        let drawn = drawn_nodes(ui);
        for id in &all {
            let Some((_, r)) = drawn.iter().find(|(d, _)| d == id) else {
                panic!(
                    "{what}: node `{id}` is not drawn (drawn: {:?})",
                    drawn.iter().map(|d| &d.0).collect::<Vec<_>>()
                );
            };
            assert!(
                r.min.x >= c.min.x + 8.0
                    && r.min.y >= c.min.y + 8.0
                    && r.max.x <= c.max.x - 8.0
                    && r.max.y <= c.max.y - 8.0,
                "{what}: node `{id}` at {r:?} is not inside the canvas {c:?} with a margin"
            );
        }
    };
    open_workspace(&mut ui);
    check(&mut ui, "first open");
    // The fit fills the canvas: the graph is not a speck in the middle.
    {
        let v = ui
            .world()
            .resource::<NodesUi>()
            .overlay
            .unwrap()
            .canvas
            .viewport;
        let c = ui.world().get::<NodeCanvas>(v).unwrap();
        let b =
            prism_inspector::widgets::node_canvas::geom::bounds_of(c.boxes.iter(), false).unwrap();
        let fills = (b.size() * c.zoom).max_element() / c.size.min_element().max(1.0);
        assert!(
            fills > 0.7,
            "the fit leaves the graph at {fills:.2} of the canvas (zoom {})",
            c.zoom
        );
    }
    // Each node as the selection (its inline values become live controls).
    for id in &all {
        select(&mut ui, &[id]);
        check(&mut ui, &format!("`{id}` selected"));
    }
    // Home fits the graph again after the view was somewhere else.
    {
        let v = ui
            .world()
            .resource::<NodesUi>()
            .overlay
            .unwrap()
            .canvas
            .viewport;
        let fit = ui.world().get::<NodeCanvas>(v).unwrap().zoom;
        let mut c = ui.world_mut().get_mut::<NodeCanvas>(v).unwrap();
        c.set_view(0.3, Vec2::new(300.0, 200.0));
        c.request_frame_all();
        ui.wait_frames(10);
        let c = ui.world().get::<NodeCanvas>(v).unwrap();
        assert!(
            (c.zoom - fit).abs() < 0.01,
            "Home gave {} and the first fit was {fit}",
            c.zoom
        );
    }
    check(&mut ui, "after Home");
    // A switch back.
    ui.world_mut().write_message(NodesUiCommand::CloseCanvas);
    ui.wait_frames(20);
    ui.world_mut().write_message(NodesUiCommand::OpenCanvas);
    ui.wait_frames(20);
    check(&mut ui, "after a switch back");
    select(&mut ui, &["lum"]);
    check(&mut ui, "`lum` selected after a switch back");
}

/// The nodes whose box is not on the screen: the pixel just inside the left edge of the body is the
/// canvas's own colour (a node's body is lighter).
fn nodes_missing_in_pixels(ui: &mut UiDriver, scale: f32) -> Vec<String> {
    let rects = drawn_nodes(ui);
    let img = ui.snapshot();
    let at = |x: f32, y: f32| {
        let (x, y) = ((x * scale) as usize, (y * scale) as usize);
        let i = (y * img.width as usize + x) * 4;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    };
    let c = canvas_rect(ui);
    let bg = at(c.max.x - 40.0, c.max.y - 40.0);
    rects
        .iter()
        .filter(|(_, r)| at(r.min.x + 4.0, r.min.y + r.height() * 0.5) == bg)
        .map(|(id, _)| id.clone())
        .collect()
}

#[test]
fn the_nodes_stay_on_the_screen_while_the_previews_start_and_stop() {
    let Some(mut ui) = rig("ws_pixels") else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, CHAIN_PATH);
    open_workspace(&mut ui);
    ui.wait_frames(20);
    let ids: Vec<String> = graph(&ui).nodes.iter().map(|n| n.id.clone()).collect();
    for round in 0..24 {
        let on = round % 2 == 0;
        ui.world_mut()
            .write_message(prism_inspector_core::graph::PreviewCommand::SetContinuous(
                on,
            ));
        select(&mut ui, &[&ids[round % ids.len()]]);
        ui.wait_frames(3 + (round % 7) as u32);
        let missing = nodes_missing_in_pixels(&mut ui, 1.0);
        assert!(
            missing.is_empty(),
            "round {round} (continuous {on}): not on the screen: {missing:?}"
        );
    }
}

// ---- goldens ------------------------------------------------------------------------------------

/// The workspace's chrome at 1600 by 1000 with the texture chain and the Blend Overlay selected:
/// the blackboard column, the selection inspector under the preview and the drawer. (The toolbar
/// shows the compile time and the preview is the rig's: neither is a golden.)
#[test]
fn the_workspace_chrome_goldens() {
    use prism_inspector::testing::Crop;
    use prism_test::Tolerance;
    let Some(mut ui) = workspace_rig("ws_golden", Vec2::new(1600.0, 1000.0), 1.0, FILES) else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, CHAIN_PATH);
    ui.wait_frames(20);
    open_workspace(&mut ui);
    let v = ui
        .world()
        .resource::<NodesUi>()
        .overlay
        .unwrap()
        .canvas
        .viewport;
    if let Some(mut c) = ui.world_mut().get_mut::<NodeCanvas>(v) {
        c.cancel_frame_all();
        c.set_view(0.85, Vec2::new(30.0, 20.0));
    }
    select(&mut ui, &["blend"]);
    ui.wait_frames(40);
    let tol = Tolerance::MaxDiff { max: 40, mean: 1.0 };
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Crop::Rect(Rect::from_corners(Vec2::new(x0, y0), Vec2::new(x1, y1)))
    };
    ui.golden("workspace_blackboard", rect(0.0, 42.0, 260.0, 975.0), tol);
    ui.golden(
        "workspace_inspector_node",
        rect(1085.0, 390.0, 1600.0, 830.0),
        tol,
    );
    ui.golden("workspace_drawer", rect(262.0, 797.0, 1078.0, 975.0), tol);
}

// ---- the pictures of the docs ------------------------------------------------------------------

/// `docs/ux/img/u7/rig_*.png` (the test rig: the Graphs list, the workspace at 1600 and the narrow
/// window of 1280; the windowed example writes the other pictures):
///
///   cargo test -p prism_inspector --test nodes_workspace pictures -- --ignored --nocapture
#[test]
#[ignore = "writes the pictures of docs/ux/img/u7"]
fn pictures() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ux/img/u7");
    let save = |ui: &mut UiDriver, name: &str| {
        // (The rig has no shaders for the previews' pipelines: its toasts are not the picture.)
        ui.world_mut()
            .resource_scope(|w, mut t: Mut<prism_inspector::widgets::kit::Toasts>| {
                let mut c = w.commands();
                t.clear(&mut c);
            });
        ui.wait_frames(6);
        let img = ui.snapshot();
        let p = dir.join(format!("{name}.png"));
        img.save_png(&p).expect("writes");
        println!("SHOT {}", p.display());
    };
    for (name, size) in [
        ("1600", Vec2::new(1600.0, 1000.0)),
        ("narrow_1280", Vec2::new(1280.0, 800.0)),
    ] {
        let Some(mut ui) = workspace_rig("ws_pictures", size, 1.0, FILES) else {
            return;
        };
        open_nodes(&mut ui, 3);
        open_graph(&mut ui, CHAIN_PATH);
        ui.wait_frames(20);
        if name == "1600" {
            save(&mut ui, "rig_graphs_list");
        }
        open_workspace(&mut ui);
        let v = ui
            .world()
            .resource::<NodesUi>()
            .overlay
            .unwrap()
            .canvas
            .viewport;
        if let Some(mut c) = ui.world_mut().get_mut::<NodeCanvas>(v) {
            c.cancel_frame_all();
            c.set_view(0.85, Vec2::new(30.0, 20.0));
        }
        select(&mut ui, &["blend"]);
        ui.wait_frames(40);
        save(&mut ui, &format!("rig_workspace_{name}"));
    }
}
