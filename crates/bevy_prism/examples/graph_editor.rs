//! The shader graph editor (`docs/guide/inspector.md`, "The Nodes tab"): a sphere drawn by
//! `materials/graph_editor.pgraph`, and the inspector's Nodes tab to edit that graph **live**: open
//! the canvas, add nodes with the palette, wire them, undo, and the sphere changes as the generated
//! shader is rebuilt.
//!
//!   BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Nodes PRISM_CANVAS=1 \
//!     cargo run -p bevy_prism --example graph_editor --features inspector
//!
//! In the canvas: drag from a port to wire it (drop on empty canvas to search a node that fits),
//! Space or right click to add a node, middle drag or Space + drag to pan, the wheel to zoom,
//! `Delete`, `F`, `A`, Cmd + `Z` and Cmd + Shift + `Z`, `Esc` to close. Nothing is saved to disk
//! (Save is the next session's): the edits live in the running app.
//!
//! Check (`PRISM_EXIT_AFTER`, with `PRISM_INSPECTOR_CHECK=1`): `support/graph_editor_script.rs`
//! builds a Color node and a Mul through the canvas's real events, connects them to the output
//! and checks by pixels that the sphere turns red, that five undos bring the grey one back exactly
//! and five redos the red one. `PRISM_INSPECTOR_SHOTS=<folder>` saves the screenshots.
//!
//! The script then opens `materials/graph_preview/texture_chain.pgraph` (a texture-effect chain
//! on `textures/bricks.png`) and checks the thumbnails (session G7): every node with a value
//! shows its own output, the eye in a title bar closes and opens one, the size button makes one
//! large, "Preview this node" puts a node's value on the material sphere of the Nodes tab, and
//! the global switch turns them all off.
//!
//! Then (session G9) it opens the 71-node rock graph (`materials/rock_graph.pgraph`) and a light graph
//! in the canvas, and presses **Convert to code** on the rock: the `.wesl` and the Rust snippet are
//! written to a temporary folder, never to the assets.
//!
//! `PRISM_GRAPH_BENCH=1` (in `--release`) measures the canvas's cost: `support/graph_editor_bench.rs`.
use bevy::prelude::*;
use bevy_prism::example::{ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin};
use bevy_prism::inspector::panels::nodes::NodesUiCommand;
use bevy_prism::inspector_core::graph::NodesPanelCommand;
use bevy_prism::prelude::*;

#[path = "support/graph_editor_bench.rs"]
mod bench;
#[path = "support/graph_editor_script.rs"]
mod script;

fn main() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism: graph editor".into(),
                // The thumbnails' bench wants a canvas big enough to show 32 nodes at a readable zoom
                // (the UI is drawn at a scale of 2 here).
                resolution: if bench::preview_enabled() { (2800, 1720) } else { (1400, 860) }
                    .into(),
                // The cost measurement wants frames that are not paced by the display.
                present_mode: if bench::enabled() {
                    bevy::window::PresentMode::AutoNoVsync
                } else {
                    default()
                },
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        DynamicSurfaceMaterialPlugin,
        PrismExamplePlugin,
    ))
    .insert_resource(script::EditorScript::from_env())
    .add_systems(Startup, setup)
    .add_systems(Update, (script::run, verdict).chain());
    if bench::enabled() {
        bench::install(&mut app);
    }
    app.run()
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut ui: MessageWriter<NodesUiCommand>,
    mut graphs: MessageWriter<NodesPanelCommand>,
) {
    let graph: Handle<DynamicSurfaceMaterial> = server.load(script::GRAPH);
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.4).mesh().uv(96, 48))),
        DynamicMaterial3d(graph),
        Transform::from_xyz(0.0, 1.4, 0.0),
    ));
    // The texture-effect chain of the thumbnails: its material has a texture, so each node's
    // thumbnail shows its own output on that texture's real UVs.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.7).mesh().uv(48, 24))),
        DynamicMaterial3d(server.load(script::CHAIN_MATERIAL)),
        Transform::from_xyz(-3.0, 0.7, 0.5),
    ));
    // The acceptance graph (session G9): its thumbnails and "Convert to code" in the script.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.7).mesh().uv(48, 24))),
        DynamicMaterial3d(server.load(script::ROCK_MATERIAL)),
        Transform::from_xyz(3.0, 0.7, 0.5),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.2, 0.21, 0.24),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 2.6, 6.2).looking_at(Vec3::new(0.0, 1.3, 0.0), Vec3::Y),
    ));
    // `PRISM_CANVAS=1`: open the graph and its canvas at startup (the check does it itself).
    if std::env::var("PRISM_CANVAS").is_ok_and(|v| v == "1") {
        graphs.write(NodesPanelCommand::Open { path: script::GRAPH.into() });
        ui.write(NodesUiCommand::OpenCanvas);
    }
}

/// Without the script the check is only that the sphere drew; with it, the script's verdict.
fn verdict(script: Res<script::EditorScript>, mut check: ResMut<ExampleCheck>) {
    if script.enabled {
        let (ok, text) = script.verdict();
        check.set(ok, text);
    } else {
        check.set(true, "graph_editor: set PRISM_INSPECTOR_CHECK=1 to run the editor script");
    }
}
