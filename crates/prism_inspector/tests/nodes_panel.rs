//! The Nodes tab (`panels::nodes`, session G5): it lists the `.pgraph` assets from the asset
//! source, opens one through `NodesPanelCommand::Open`, shows its properties, and its button opens
//! the canvas overlay, which `Esc` closes. The files are in an in-memory asset source.
//!
//!   cargo test -p prism_inspector --test nodes_panel

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use prism_gpu::TextureFormat;
use prism_inspector::panels::nodes::{NodesUi, NodesUiCommand};
use prism_inspector::widgets::*;
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand, PgraphIndex, RescanPgraph};
use prism_test::{GpuTestConfig, GpuTestContext};

const GRAPH: &str = r#"Graph(
    version: 1,
    kind: Surface,
    contract: "surface@1",
    name: "demo",
    host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [
        Param(name: "tint", ty: Color, default: Rgba(0.8, 0.8, 0.8, 1.0)),
        Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 2.0)),
    ],
    nodes: [
        (id: "out", op: SurfaceOutput, in: (base_color: From("tint", "rgb")), at: (300, 0)),
        (id: "tint", op: Property("tint"), at: (0, 0)),
    ],
)
"#;

fn setup(name: &str) -> Option<GpuTestContext> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    fs.write("materials/demo.pgraph", GRAPH);
    fs.write("materials/lib/sub.pgraph", "Graph(version: 1, kind: Subgraph(inputs: [(name: \"x\", ty: F32)], outputs: [(name: \"y\", ty: F32)]), contract: \"subgraph@1\", name: \"sub\", host: None, settings: (model: Lit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true), properties: [], nodes: [(id: \"i\", op: SubInput(\"x\"), at: (0, 0)), (id: \"o\", op: SubOutput(\"y\"), in: (v: From(\"i\")), at: (200, 0))])");
    gpu.app()
        .add_plugins((InspectorPlugin, prism_asset::PgraphPlugin::default()));
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            1200,
            800,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target,
            scale_factor: 1.0,
        }),
    ));
    Some(gpu)
}

fn key(gpu: &mut GpuTestContext, code: KeyCode, logical: Key) {
    let window = gpu
        .world_mut()
        .query_filtered::<Entity, With<Window>>()
        .iter(gpu.world())
        .next()
        .unwrap_or(Entity::PLACEHOLDER);
    for state in [ButtonState::Pressed, ButtonState::Released] {
        gpu.world_mut().write_message(KeyboardInput {
            key_code: code,
            logical_key: logical.clone(),
            state,
            text: None,
            repeat: false,
            window,
        });
        gpu.update_n(2);
    }
}

#[test]
fn the_tab_lists_graphs_opens_one_and_the_canvas_overlay_opens_and_closes_with_esc() {
    let Some(mut gpu) = setup("nodes_panel") else {
        return;
    };
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Nodes));
    gpu.update_until("the .pgraph files are listed", 300, |w| {
        w.resource::<PgraphIndex>().files.len() == 2
    });
    gpu.update_n(3);
    let index = gpu.world().resource::<PgraphIndex>();
    assert_eq!(index.files[0].path, "materials/demo.pgraph");
    assert_eq!(index.files[1].path, "materials/lib/sub.pgraph");
    assert!(
        index.files.iter().all(|f| f.graph.is_some()),
        "{:?}",
        index.files
    );
    assert_eq!(
        gpu.world().resource::<NodesUi>().rows,
        ["materials/demo.pgraph", "materials/lib/sub.pgraph"]
    );
    // The first row of the list shows the graph (the cells hold the visible window).
    let list = gpu
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Nodes)
        .unwrap();
    let cells = gpu
        .world()
        .get::<VirtualTableData>(list)
        .unwrap()
        .cells
        .clone();
    assert_eq!(cells[0][..2], ["demo".to_string(), "Surface".to_string()]);
    assert_eq!(cells[1][1], "Subgraph");

    // Opening a row opens the graph in the editor (a task reads the file).
    gpu.world_mut().write_message(NodesPanelCommand::Open {
        path: "materials/demo.pgraph".into(),
    });
    gpu.update_until("the graph opens", 300, |w| {
        w.resource::<GraphEditor>().current().is_some()
    });
    gpu.update_n(3);
    let s = gpu.world().resource::<GraphEditor>().current().unwrap();
    assert_eq!(s.path, "materials/demo.pgraph");
    assert!(s.ok, "{:?}", s.diagnostics);
    // The properties are listed in the detail pane.
    let mut texts: Vec<String> = Vec::new();
    {
        let w = gpu.world_mut();
        let mut q = w.query::<&Text>();
        texts.extend(q.iter(w).map(|t| t.0.clone()));
    }
    // (The properties are editable now: each has a name field, a type, a default and a range.)
    assert!(texts.iter().any(|t| t == "Properties"));
    let names: Vec<String> = {
        let w = gpu.world_mut();
        let mut q = w.query::<&prism_inspector::widgets::node_canvas::controls::NodeControl>();
        q.iter(w)
            .filter_map(|c| match &c.target {
                prism_inspector_core::graph::ControlTarget::PropName { name } => Some(name.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(names, ["tint", "gain"], "one name field per property");
    assert!(
        texts.iter().any(|t| t.contains("2 nodes · 1 wires")),
        "the status line"
    );

    // The overlay: closed at first, open on the command, closed by Esc.
    assert!(!gpu.world().resource::<NodesUi>().canvas_open);
    gpu.world_mut().write_message(NodesUiCommand::OpenCanvas);
    gpu.update_n(4);
    let ui = gpu.world().resource::<NodesUi>();
    assert!(ui.canvas_open);
    let overlay = ui.overlay.expect("built on first use");
    let root = gpu.world().get::<Node>(overlay.root).unwrap();
    assert_eq!(root.display, Display::Flex);
    // The inspector column stays visible: the overlay stops at its left edge.
    assert_eq!(
        root.right,
        Val::Px(prism_inspector::panels::WIDTH + 18.0),
        "inset overlay"
    );
    let canvas = gpu
        .world()
        .get::<NodeCanvas>(overlay.canvas.viewport)
        .unwrap();
    assert!(canvas.active);
    assert_eq!(canvas.boxes.len(), 2, "the canvas shows the open graph");
    gpu.world_mut()
        .write_message(NodesUiCommand::ToggleMaximize);
    gpu.update_n(3);
    let root = gpu.world().get::<Node>(overlay.root).unwrap();
    assert_eq!(
        root.right,
        Val::Px(prism_inspector::panels::WIDTH),
        "maximized"
    );
    key(&mut gpu, KeyCode::Escape, Key::Escape);
    assert!(
        !gpu.world().resource::<NodesUi>().canvas_open,
        "Esc closes it"
    );
    let root = gpu.world().get::<Node>(overlay.root).unwrap();
    assert_eq!(root.display, Display::None);
    assert!(
        !gpu.world()
            .get::<NodeCanvas>(overlay.canvas.viewport)
            .unwrap()
            .active
    );
    gpu.world_mut().write_message(RescanPgraph);
    gpu.update_n(5);
}

// --- Session G6: the tools of the tab --------------------------------------------------------

use std::sync::Arc;

use bevy::asset::AssetPath;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_asset::{MatSaveStore, MatStore};
use prism_inspector::panels::nodes::NodesTools;
use prism_inspector::widgets::node_canvas::controls::NodeControl;
use prism_inspector_core::graph::ControlTarget;
use prism_nodes::Lit;

struct MemStore(prism_test::HotAssets);

impl MatStore for MemStore {
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String> {
        self.0
            .read(&path.path().to_string_lossy())
            .ok_or_else(|| format!("{path}: does not exist"))
    }
    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String> {
        self.0.write(&path.path().to_string_lossy(), text);
        Ok(())
    }
}

/// An unlit graph with a type error on `out.roughness` (a Color into an f32) and a Const.
const BROKEN: &str = r#"Graph(
    version: 1, kind: Surface, contract: "surface@1", name: "broken", host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 2.0))],
    nodes: [
        (id: "k", op: Const(Rgba(1.0, 0.0, 0.0, 1.0)), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("k")), at: (300, 0)),
    ],
)
"#;

fn label_button(gpu: &mut GpuTestContext, label: &str) -> Entity {
    let w = gpu.world_mut();
    let mut q = w.query::<(Entity, &Text)>();
    let texts: Vec<Entity> = q
        .iter(w)
        .filter(|(_, t)| t.0 == label)
        .map(|(e, _)| e)
        .collect();
    for mut e in texts {
        loop {
            if w.get::<bevy::ui_widgets::Button>(e).is_some() {
                return e;
            }
            match w.get::<ChildOf>(e) {
                Some(p) => e = p.parent(),
                None => break,
            }
        }
    }
    panic!("no button `{label}`");
}

fn press(gpu: &mut GpuTestContext, label: &str) {
    let e = label_button(gpu, label);
    gpu.world_mut().trigger(Activate { entity: e });
    gpu.update_n(3);
}

fn all_text(gpu: &mut GpuTestContext) -> Vec<String> {
    let w = gpu.world_mut();
    let mut q = w.query::<&Text>();
    q.iter(w).map(|t| t.0.clone()).collect()
}

fn control(gpu: &mut GpuTestContext, t: ControlTarget) -> Entity {
    let w = gpu.world_mut();
    let mut q = w.query::<(Entity, &NodeControl)>();
    q.iter(w)
        .find(|(_, c)| c.target == t)
        .map(|(e, _)| e)
        .unwrap_or_else(|| panic!("no control {t:?}"))
}

#[test]
fn problems_code_and_selection_in_the_tab_and_a_fix_one_click_away() {
    let Some(mut gpu) = setup("tab_problems") else {
        return;
    };
    let fs = gpu.hot_assets().unwrap().clone();
    fs.write("materials/broken.pgraph", BROKEN);
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Nodes));
    gpu.world_mut().write_message(NodesPanelCommand::Open {
        path: "materials/broken.pgraph".into(),
    });
    gpu.update_until("the graph opens", 300, |w| {
        w.resource::<GraphEditor>().current().is_some()
    });
    gpu.update_n(4);
    // Problems: the error, with the node and the port it names.
    let texts = all_text(&mut gpu);
    assert!(
        texts.iter().any(|t| t.starts_with("Problems (1 errors")),
        "{:?}",
        texts
            .iter()
            .filter(|t| t.starts_with("Problems"))
            .collect::<Vec<_>>()
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("`SurfaceOutput` input `roughness`")),
        "the message"
    );
    // Clicking the row of the (virtual) list selects the node and opens the canvas on it (framed).
    let table = {
        let w = gpu.world_mut();
        let mut q =
            w.query_filtered::<Entity, With<prism_inspector::panels::nodes::ProblemTable>>();
        q.iter(w)
            .next()
            .expect("the Problems list is a virtual table")
    };
    gpu.world_mut()
        .trigger(prism_inspector::widgets::virtual_table::RowActivated {
            entity: table,
            row: 0,
        });
    gpu.update_n(4);
    let s = gpu.world().resource::<GraphEditor>().current().unwrap();
    assert_eq!(s.selection.nodes.iter().collect::<Vec<_>>(), ["out"]);
    assert!(
        gpu.world().resource::<NodesUi>().canvas_open,
        "the canvas opened to show it"
    );
    let texts = all_text(&mut gpu);
    assert!(
        texts.iter().any(|t| t.starts_with("Node `out`")),
        "the node's section"
    );
    // The node carries a badge on the canvas.
    let badges = {
        let w = gpu.world_mut();
        let mut q = w.query::<&prism_inspector::widgets::node_canvas::NodeBadge>();
        q.iter(w).count()
    };
    assert_eq!(badges, 1, "one node has a problem");
    // Fix the type: a Swizzle would do, here just wire a number into roughness through the model.
    gpu.world_mut().write_message(NodesPanelCommand::SetConst {
        node: "out".into(),
        port: Some("roughness".into()),
        value: Lit::F32(0.4),
        is_final: true,
    });
    gpu.update_n(4);
    let texts = all_text(&mut gpu);
    assert!(
        texts.iter().any(|t| t.starts_with("Problems (0 errors")),
        "the list follows the graph"
    );
    assert!(texts.iter().any(|t| t == "no problems"));
    // Code: "Show code" on the selected node expands the view and marks its lines.
    gpu.world_mut().write_message(NodesPanelCommand::Select {
        nodes: vec!["out".into()],
        extend: false,
    });
    gpu.update_n(2);
    press(&mut gpu, "Show code");
    gpu.update_n(3);
    assert!(gpu.world().resource::<NodesTools>().code_open);
    // The Code view is a virtual table of every line of the module (no 500-line cap): the visible
    // rows exist, the marked lines carry a bar, and the view starts at the first one.
    let (rows, first, bars) = {
        let w = gpu.world_mut();
        let mut q = w.query::<(
            &prism_inspector::widgets::VirtualTable,
            &prism_inspector::widgets::VirtualTableData,
            &prism_inspector::panels::nodes::CodeTable,
        )>();
        let (t, d, _) = q.iter(w).next().expect("the Code view is a virtual table");
        (
            t.rows,
            t.first,
            d.cells.iter().filter(|c| c[0] == "▌").count(),
        )
    };
    assert!(rows > 5, "the generated module is listed ({rows} lines)");
    assert!(bars > 0, "the selected node's lines are marked ({first})");
}

#[test]
fn the_tab_edits_properties_settings_pause_and_saves() {
    let Some(mut gpu) = setup("tab_edit") else {
        return;
    };
    let fs = gpu.hot_assets().unwrap().clone();
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    gpu.world_mut()
        .insert_resource(prism_inspector_core::graph::GraphClipboard { system: false });
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Nodes));
    gpu.world_mut().write_message(NodesPanelCommand::Open {
        path: "materials/demo.pgraph".into(),
    });
    gpu.update_until("the graph opens", 300, |w| {
        w.resource::<GraphEditor>().current().is_some()
    });
    gpu.update_n(4);
    let g = |gpu: &GpuTestContext| {
        gpu.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .graph
            .clone()
    };
    // A default is a number input of the property.
    let d = control(
        &mut gpu,
        ControlTarget::Prop {
            name: "gain".into(),
            part: prism_inspector_core::graph::PropertyPart::Default,
        },
    );
    gpu.world_mut().trigger(ValueChange {
        source: d,
        value: 1.75f32,
        is_final: true,
    });
    gpu.update_n(3);
    assert!(
        matches!(g(&gpu).property("gain"), Some(prism_nodes::Property::Param { default: Lit::F32(x), .. }) if *x == 1.75)
    );
    // A setting is a checkbox; a rename is text that commits when it loses the focus.
    let ds = control(
        &mut gpu,
        ControlTarget::Setting {
            part: prism_inspector_core::graph::SettingsPart::DoubleSided,
        },
    );
    gpu.world_mut().trigger(ValueChange {
        source: ds,
        value: true,
        is_final: true,
    });
    gpu.update_n(3);
    assert!(g(&gpu).settings.double_sided);
    let name = control(
        &mut gpu,
        ControlTarget::PropName {
            name: "gain".into(),
        },
    );
    gpu.world_mut()
        .get_mut::<bevy::text::EditableText>(name)
        .unwrap()
        .editor_mut()
        .set_text("strength");
    gpu.world_mut()
        .trigger(bevy::input_focus::FocusLost { entity: name });
    gpu.update_n(4);
    assert!(g(&gpu).property("strength").is_some() && g(&gpu).property("gain").is_none());
    // "Add property" adds one (a name that is free); the tab then has a field for it.
    press(&mut gpu, "Add property");
    assert_eq!(g(&gpu).properties.len(), 3);
    gpu.update_n(3);
    let n = g(&gpu).properties[2].name().to_string();
    control(&mut gpu, ControlTarget::PropName { name: n });
    // Pause compile is a checkbox.
    let pause = {
        let w = gpu.world_mut();
        let mut q =
            w.query_filtered::<Entity, With<prism_inspector::panels::nodes::PauseCheckbox>>();
        q.iter(w).next().unwrap()
    };
    gpu.world_mut().trigger(ValueChange {
        source: pause,
        value: true,
        is_final: true,
    });
    gpu.update_n(2);
    assert!(gpu.world().resource::<GraphEditor>().paused);
    gpu.world_mut().trigger(ValueChange {
        source: pause,
        value: false,
        is_final: true,
    });
    gpu.update_n(2);
    // The Save button writes the canonical text and the tab says it is saved.
    assert!(
        gpu.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .dirty()
    );
    press(&mut gpu, "Save (Cmd+S)");
    gpu.update_n(3);
    let text = fs.read("materials/demo.pgraph").unwrap();
    assert!(
        text.contains("strength") && text.contains("double_sided: true"),
        "{text}"
    );
    assert!(
        !gpu.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .dirty()
    );
    let texts = all_text(&mut gpu);
    assert!(
        texts.iter().any(|t| t.contains("· saved")),
        "{:?}",
        texts
            .iter()
            .filter(|t| t.contains("materials/demo"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_control_in_the_tab_follows_the_graph_when_it_changes_elsewhere() {
    let Some(mut gpu) = setup("tab_follow") else {
        return;
    };
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Nodes));
    gpu.world_mut().write_message(NodesPanelCommand::Open {
        path: "materials/demo.pgraph".into(),
    });
    gpu.update_until("the graph opens", 300, |w| {
        w.resource::<GraphEditor>().current().is_some()
    });
    gpu.world_mut().write_message(NodesPanelCommand::AddOp {
        op: prism_nodes::Op::Mix,
        label: None,
        at: (100.0, 200.0),
    });
    gpu.update_n(5);
    // (The new node is selected.) `Mix.t` has a default, so it has a control.
    let t = ControlTarget::Input {
        node: "mix".into(),
        port: "t".into(),
    };
    let e = control(&mut gpu, t.clone());
    gpu.world_mut().write_message(NodesPanelCommand::SetConst {
        node: "mix".into(),
        port: Some("t".into()),
        value: Lit::F32(0.8),
        is_final: true,
    });
    gpu.update_n(20);
    let shown = gpu.world().get::<NodeControl>(e).unwrap().shown.clone();
    assert!(
        matches!(shown, prism_inspector_core::graph::ControlKind::Number { value, .. } if value == 0.8),
        "the tab's widget follows the model: {shown:?}"
    );
    let v = gpu
        .world()
        .get::<bevy::feathers::controls::NumberInputValue>(e)
        .cloned();
    assert!(
        matches!(v, Some(bevy::feathers::controls::NumberInputValue::F32(x)) if x == 0.8),
        "and has it: {v:?}"
    );
    // The text the user reads is in the input's `EditableText` (a descendant).
    let shown_text = {
        let w = gpu.world_mut();
        let mut stack = vec![e];
        let mut found = None;
        while let Some(x) = stack.pop() {
            if let Some(t) = w.get::<bevy::text::EditableText>(x) {
                found = Some(t.value().to_string());
                break;
            }
            if let Some(c) = w.get::<Children>(x) {
                stack.extend(c.iter());
            }
        }
        found
    };
    assert_eq!(shown_text.as_deref(), Some("0.8"), "and shows it");
}
