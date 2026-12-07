//! The graph workspace's rig: the inspector (all of it) with a few `.pgraph` files, rendered into
//! an image at a window size and a display scale, driven by the synthetic pointer and keyboard of
//! `UiDriver`.
#![allow(dead_code)]

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use prism_inspector::panels::nodes::{NodesUi, NodesUiCommand};
use prism_inspector::testing::{UiConfig, UiDriver};
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand};
use prism_test::GpuTestConfig;

/// The texture-effect chain of the U6 screenshots (13 nodes, a Property of each kind).
pub const CHAIN: &str =
    include_str!("../../../bevy_prism/assets/materials/graph_preview/texture_chain.pgraph");
/// Its path.
pub const CHAIN_PATH: &str = "materials/graph_preview/texture_chain.pgraph";

/// A tiny graph with a type error on `out.roughness` (a Color into an f32) and a Const.
pub const BROKEN: &str = r#"Graph(
    version: 1, kind: Surface, contract: "surface@1", name: "broken", host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 2.0))],
    nodes: [
        (id: "k", op: Const(Rgba(1.0, 0.0, 0.0, 1.0)), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("k")), at: (300, 0)),
    ],
)
"#;

/// A small graph with two params, a texture and a node that uses one of the params.
pub const SMALL: &str = r#"Graph(
    version: 1, kind: Surface, contract: "surface@1", name: "small", host: None,
    settings: (model: Unlit, blend: Opaque, cull: Back, double_sided: false, prepass: true, shadows: true),
    properties: [
        Param(name: "tint", ty: Color, default: Rgba(0.8, 0.4, 0.2, 1.0)),
        Param(name: "gain", ty: F32, default: 1.0, ui: Range(0.0, 2.0)),
        Texture(name: "albedo", dim: D2),
    ],
    nodes: [
        (id: "tint", op: Property("tint"), at: (0, 0)),
        (id: "mul", op: Mul, in: (a: From("tint", "rgb"), b: Const(2.0)), at: (260, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("mul")), at: (560, 0)),
    ],
)
"#;

/// The inspector with the files in `files` (`(path, text)`), in a window of `size` at display scale
/// `dpr`; opened on the Nodes page.
pub fn workspace_rig(
    name: &str,
    size: Vec2,
    dpr: f32,
    files: &'static [(&'static str, &'static str)],
) -> Option<UiDriver> {
    let mut ui = UiDriver::with_setup(
        name,
        UiConfig {
            size,
            dpr,
            ..default()
        },
        GpuTestConfig {
            hot_reload: true,
            ..default()
        },
        move |gpu| {
            let fs = gpu.hot_assets().expect("hot_reload").clone();
            for (p, t) in files {
                fs.write(p, t);
            }
        },
        |app| {
            app.add_plugins((InspectorPlugin, prism_asset::DynamicSurfaceMaterialPlugin));
        },
    )?;
    // A scene under the UI: the workspace is drawn over it.
    let target = ui.target().clone();
    {
        let w = ui.world_mut();
        let ball = w.resource_mut::<Assets<Mesh>>().add(Sphere::new(1.0));
        let mat = w
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: prism_inspector::theme::default_color(
                    prism_inspector::theme::token::ACCENT_MATERIALS,
                ),
                ..default()
            });
        w.spawn((
            Mesh3d(ball),
            MeshMaterial3d(mat),
            Transform::from_xyz(0.0, 1.0, 0.0),
        ));
        w.spawn((
            DirectionalLight {
                illuminance: 9000.0,
                ..default()
            },
            Transform::from_xyz(4.0, 8.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        w.spawn((
            Camera3d::default(),
            Camera {
                order: -1,
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget {
                handle: target,
                scale_factor: 1.0,
            }),
            Transform::from_xyz(0.0, 2.2, 7.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
        ));
    }
    {
        let w = ui.world_mut();
        let mut q = w.query_filtered::<&mut Camera, With<Camera2d>>();
        for mut cam in q.iter_mut(w) {
            cam.clear_color = ClearColorConfig::None;
        }
    }
    let stage = ui.stage();
    ui.world_mut()
        .entity_mut(stage)
        .remove::<bevy::feathers::theme::ThemeBackgroundColor>()
        .insert(BackgroundColor(Color::NONE));
    ui.wait_frames(2);
    Some(ui)
}

/// Opens the inspector on the Nodes page, waits for the files to be listed.
pub fn open_nodes(ui: &mut UiDriver, files: usize) {
    ui.world_mut().write_message(InspectorUiCommand::Open(true));
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Nodes));
    ui.wait_until("the page", 90, |w| {
        w.resource::<InspectorUi>().details(Panel::Nodes).is_some()
    });
    ui.wait_until("the .pgraph files are listed", 300, move |w| {
        w.resource::<prism_inspector_core::graph::PgraphIndex>()
            .files
            .len()
            >= files
    });
    ui.wait_frames(6);
}

/// Opens graph `path` in the editor and waits until it is open.
pub fn open_graph(ui: &mut UiDriver, path: &str) {
    ui.world_mut().write_message(NodesPanelCommand::Open {
        path: path.to_string(),
    });
    let p = path.to_string();
    ui.wait_until("the graph opens", 300, move |w| {
        w.resource::<GraphEditor>()
            .current()
            .is_some_and(|s| s.path == p && s.ok)
    });
    ui.wait_frames(4);
}

/// Opens the workspace and waits until its canvas has drawn the graph.
pub fn open_workspace(ui: &mut UiDriver) {
    ui.world_mut().write_message(NodesUiCommand::OpenCanvas);
    ui.wait_until("the workspace", 120, |w| {
        w.resource::<NodesUi>().canvas_open && w.resource::<NodesUi>().overlay.is_some()
    });
    ui.wait_frames(10);
}

/// Writes the stage as it is now (an animated UI never stops changing) to `target/prism/ui`.
pub fn shot(ui: &mut UiDriver, name: &str) -> std::path::PathBuf {
    let img = ui.snapshot();
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/prism/ui")
        .join(format!("{name}.png"));
    img.save_png(&path)
        .unwrap_or_else(|e| panic!("could not write {}: {e}", path.display()));
    println!("SHOT {}", path.display());
    path
}
