//! The shader graph's **post** target (`kind: Post`, Phase 6 session G8): a typed
//! `PostProcessMaterial` whose `post()` is a graph. The vignette of `post_effects`, written once in
//! WESL (`assets/post/vignette.wesl`) and once as nodes (`assets/post/vignette_graph.pgraph`: the
//! pixel's `uv`, the target's `size`, a length, a `Pow`, a `Mix`, a `PostOutput`), on the same
//! scene of three lanterns and a floor.
//!
//! The check (`PRISM_EXIT_AFTER`) swaps the camera's effect and compares captures pixel for pixel:
//!
//! 1. the graph's vignette is the hand-written one: **0 differing pixels** (and both darken the
//!    corners and leave the center);
//! 2. a control (the graph with another intensity) differs, and changing a graph param creates no
//!    pipeline (`prism_post_*` +0, like a hand-written effect);
//! 3. the host check ran at registration: the graph's declared `reads` are covered by the Rust
//!    type's (none), and no graph diagnostic is an error.
//!
//!   cargo run -p bevy_prism --example graph_post
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example graph_post   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::asset::GraphDiagnostics;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
};
use bevy_prism::material::post::PostPipelineCount;
use bevy_prism::prelude::*;

#[path = "support/graph_targets.rs"]
mod graph_targets;
use graph_targets::{Vignette, VignetteGraph, differing};

/// Script frames: the plain scene, the hand-written vignette, the graph's, the control.
const PLAIN: u32 = 60;
const REF_ON: u32 = 70;
const REF_CAPTURE: u32 = 100;
const GRAPH_ON: u32 = 110;
const GRAPH_CAPTURE: u32 = 140;
const CONTROL_ON: u32 = 150;
const CONTROL_CAPTURE: u32 = 180;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — graph_post".into(),
                    resolution: (1200, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
            // `.pgraph` as a shader: before the typed effects that name one.
            PgraphPlugin::default(),
        ))
        .add_post_process_material::<Vignette>()
        .add_post_process_material::<VignetteGraph>()
        .add_systems(Startup, setup)
        .add_systems(Update, (flicker, verify))
        .run()
}

#[derive(Component)]
struct Lantern(f32);

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    // Three lanterns: an emissive glass bulb in a dark frame, each of its own hue.
    let hues = [
        (-2.6, Srgba::rgb(1.0, 0.55, 0.2)),
        (0.0, Srgba::rgb(0.35, 0.85, 0.6)),
        (2.6, Srgba::rgb(0.45, 0.5, 1.0)),
    ];
    for (i, (x, hue)) in hues.into_iter().enumerate() {
        let c: Color = hue.into();
        let glow: LinearRgba = hue.into();
        commands.spawn((
            Mesh3d(meshes.add(Sphere::new(0.55).mesh().uv(48, 24))),
            MeshMaterial3d(standard.add(StandardMaterial {
                base_color: c,
                emissive: glow * 2.5,
                perceptual_roughness: 0.25,
                ..default()
            })),
            Transform::from_xyz(x, 1.35, 0.0),
            Lantern(i as f32 * 2.1),
        ));
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(0.08, 1.0))),
            MeshMaterial3d(standard.add(StandardMaterial {
                base_color: Color::srgb(0.08, 0.08, 0.1),
                perceptual_roughness: 0.6,
                metallic: 0.8,
                ..default()
            })),
            Transform::from_xyz(x, 0.5, 0.0),
        ));
        commands.spawn((
            PointLight { color: c, intensity: 90_000.0, range: 7.0, ..default() },
            Transform::from_xyz(x, 1.5, 0.9),
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(16.0, 9.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.36, 0.33, 0.31),
            perceptual_roughness: 0.55,
            ..default()
        })),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(0.30, 0.34, 0.48)),
            ..default()
        },
        Msaa::Off,
        Projection::Perspective(PerspectiveProjection { fov: 0.7, ..default() }),
        Transform::from_xyz(0.0, 2.2, 7.5).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
        // Under the script the scene starts plain: the effects arrive on their frames.
        // Outside it the graph's vignette is on (Space swaps to the hand-written one).
    ));
}

/// The lanterns breathe a little (outside the script, so the captures are comparable).
fn flicker(
    time: Res<Time>,
    mut q: Query<(&Lantern, &MeshMaterial3d<StandardMaterial>)>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    if scripted() {
        return;
    }
    for (l, m) in &mut q {
        if let Some(mut mat) = mats.get_mut(&m.0) {
            let k = 2.2 + 0.4 * (time.elapsed_secs() * 1.7 + l.0).sin();
            let c = mat.base_color.to_linear();
            mat.emissive = c * k;
        }
    }
}

fn luma(c: LinearRgba) -> f32 {
    0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue
}

/// PASS: the graph's vignette equals the hand-written one (0 differing pixels), both darken the
/// corners, the control differs, and a param edit creates no pipeline.
#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    camera: Single<Entity, With<ExampleCaptureCamera>>,
    mut graph: Query<&mut VignetteGraph>,
    pipelines: Res<PostPipelineCount>,
    diagnostics: Res<GraphDiagnostics>,
    mut frame: Local<u32>,
    mut pipes: Local<(Option<usize>, Option<usize>)>,
) {
    if !scripted() {
        // Interactive: the graph's vignette from the start, pulsing a little.
        if *frame == 0 {
            commands.entity(*camera).insert(VignetteGraph::new());
        }
        *frame += 1;
        return;
    }
    *frame += 1;
    match *frame {
        PLAIN => caps.request(&mut commands, "plain"),
        REF_ON => {
            commands.entity(*camera).insert(Vignette::new());
        }
        REF_CAPTURE => caps.request(&mut commands, "ref"),
        GRAPH_ON => {
            commands.entity(*camera).remove::<Vignette>().insert(VignetteGraph::new());
        }
        GRAPH_CAPTURE => {
            caps.request(&mut commands, "graph");
            pipes.0 = Some(pipelines.get());
        }
        CONTROL_ON => {
            // A param of the graph's effect: a uniform write.
            if let Ok(mut v) = graph.single_mut() {
                v.intensity = 0.3;
            }
        }
        CONTROL_CAPTURE => {
            caps.request(&mut commands, "control");
            pipes.1 = Some(pipelines.get());
        }
        // Back to the default look for the screenshot.
        185 => {
            if let Ok(mut v) = graph.single_mut() {
                v.intensity = 0.85;
            }
        }
        _ => {}
    }
    let (Some(plain), Some(reference), Some(graph_img), Some(control)) =
        (caps.get("plain"), caps.get("ref"), caps.get("graph"), caps.get("control"))
    else {
        check.set(false, "waiting for the captures");
        return;
    };
    let (bad, n) = differing(reference, graph_img);
    let (control_bad, _) = differing(graph_img, control);
    let (w, h) = (graph_img.width() as f32, graph_img.height() as f32);
    let r = w * 0.02;
    let corner = |img: &Image| luma(mean_color(img, Vec2::new(r * 1.5, r * 1.5), r));
    let center = |img: &Image| luma(mean_color(img, Vec2::new(w * 0.5, h * 0.5), r));
    let (corner_ratio, center_ratio) =
        (corner(graph_img) / corner(plain).max(1e-6), center(graph_img) / center(plain).max(1e-6));
    let errors = !diagnostics.is_clean();
    let ok = bad == 0
        && n > 100_000
        && control_bad > 1000
        && corner_ratio < 0.5
        && center_ratio > 0.8
        && pipes.0.is_some_and(|a| a >= 1 && Some(a) == pipes.1)
        && !errors;
    check.set(
        ok,
        format!(
            "graph vignette vs hand-written: {bad} of {n} pixels differ (Exact); control (intensity 0.3) differs by {control_bad} pixels; \
             corner {corner_ratio:.2}x and center {center_ratio:.2}x the luminance without the effect; \
             prism_post_* pipelines {:?} before and after the param edit; graph errors: {errors}",
            *pipes
        ),
    );
}
