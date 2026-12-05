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
