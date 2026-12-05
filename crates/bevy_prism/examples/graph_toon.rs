//! The shader graph and **lighting** (`.pgraph`, Phase 6): four ways to get a toon look, none of
//! them with a line of WESL in the material.
//!
//! | Sphere | What it shows |
//! |---|---|
//! | `toon_model` | the `Toon` model **chosen on the output node**, its parameters packed into `Surface.custom` by the `toon_params` node |
//! | `toon_ref` | the same material written by hand (`model: Toon` in a `.mat.ron`, a `surface()` in WESL): the twin of the first |
//! | `toon_hand` | `model: Custom`: the graph forwards to a hand-written `light()` (`toon_light.wesl`) |
//! | `toon_nodes` | the same `light()` **authored as nodes**, in a `kind: Light` graph (`lights/toon.pgraph`) |
//! | `toon_stripes` | a second material that shares that light graph, with a layout of its own (its properties join the light's) |
//!
//! The check (`PRISM_EXIT_AFTER`) swaps a **probe** sphere through the materials under one sun and
//! compares the captures pixel for pixel: the model chosen on the output is the hand-written model
//! (0 differing pixels), the light as nodes is the hand-written light (0), and turning the sun
//! changes the bands (the bright side follows it). Arrow keys turn the sun.
//!
//!   cargo run -p bevy_prism --example graph_toon
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example graph_toon   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin,
};
use bevy_prism::prelude::*;

#[path = "support/graph_probe.rs"]
mod graph_probe;
use graph_probe::{differing, distinct_tones, left_right};

const R: f32 = 0.8;
/// (file, what it is), in the order of the row.
const LOOKS: [(&str, &str); 5] = [
    ("materials/graph_toon/toon_model.pgraph", "model"),
    ("materials/graph_toon/toon_ref.mat.ron", "ref"),
    ("materials/graph_toon/toon_hand.pgraph", "hand"),
    ("materials/graph_toon/toon_nodes.pgraph", "nodes"),
    ("materials/graph_toon/toon_stripes.pgraph", "stripes"),
];

#[derive(Resource)]
struct Looks(Vec<Handle<DynamicSurfaceMaterial>>);

#[derive(Component)]
struct Probe;

#[derive(Component)]
struct Sun;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — graph_toon".into(),
                    resolution: (1200, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            DynamicSurfaceMaterialPlugin,
            PrismExamplePlugin,
        ))
        .add_systems(Startup, setup)
        .add_systems(Update, (turn_the_sun, verify))
        .run()
}

fn x_of(i: usize) -> f32 {
    (i as f32 - 2.0) * 2.2
}

/// The sun, from the left (`-1`) or the right (`+1`) and above.
fn sun_at(side: f32) -> Transform {
    Transform::from_xyz(5.0 * side, 4.5, 4.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y)
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let looks = Looks(LOOKS.iter().map(|(p, _)| server.load(*p)).collect());
    let sphere = meshes.add(Sphere::new(R).mesh().uv(64, 32));
    for (i, h) in looks.0.iter().enumerate() {
        commands.spawn((
            Mesh3d(sphere.clone()),
            DynamicMaterial3d(h.clone()),
            Transform::from_xyz(x_of(i), R, -0.6),
        ));
    }
    // The probe: the material under test, in front.
    commands.spawn((
        Probe,
        Mesh3d(sphere),
        DynamicMaterial3d(looks.0[0].clone()),
        Transform::from_xyz(0.0, R, 2.3),
    ));
    commands.insert_resource(looks);
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(16.0, 9.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.33, 0.36),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        Sun,
        DirectionalLight { illuminance: 7000.0, shadow_maps_enabled: true, ..default() },
        sun_at(-1.0),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 0.62, ..default() }),
        Transform::from_xyz(0.0, 3.4, 9.2).looking_at(Vec3::new(0.0, 0.6, 0.6), Vec3::Y),
    ));
}

/// Left and right arrows turn the sun (not under the script, which places it itself).
fn turn_the_sun(keys: Res<ButtonInput<KeyCode>>, mut sun: Single<&mut Transform, With<Sun>>) {
    if std::env::var_os("PRISM_EXIT_AFTER").is_some() {
        return;
    }
    let turn =
        f32::from(keys.pressed(KeyCode::ArrowRight)) - f32::from(keys.pressed(KeyCode::ArrowLeft));
    if turn != 0.0 {
        sun.rotate_around(Vec3::new(0.0, 0.5, 0.0), Quat::from_rotation_y(-turn * 0.03));
    }
}

/// Frames before the first capture: the materials and their pipelines are ready.
const WARMUP: u32 = 70;
/// Frames between swapping the probe's material and capturing it.
const SETTLE: u32 = 4;

/// One capture: which material the probe has, and where the sun is.
struct Shot {
    name: &'static str,
    look: usize,
    sun: f32,
}

const SHOTS: [Shot; 5] = [
    Shot { name: "model", look: 0, sun: -1.0 },
    Shot { name: "ref", look: 1, sun: -1.0 },
    Shot { name: "hand", look: 2, sun: -1.0 },
    Shot { name: "nodes", look: 3, sun: -1.0 },
    Shot { name: "turned", look: 3, sun: 1.0 },
];

#[derive(Default)]
struct Verify {
    frame: u32,
    /// The shot being taken and the frame it was set up on.
    shot: usize,
    since: u32,
    requested: bool,
    result: Option<(bool, String)>,
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    looks: Res<Looks>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut probe: Single<(&Transform, &mut DynamicMaterial3d), With<Probe>>,
    mut sun: Single<&mut Transform, (With<Sun>, Without<Probe>)>,
    mut s: Local<Verify>,
) {
    // Only under PRISM_EXIT_AFTER: the check swaps the probe's material and turns the sun.
    if std::env::var_os("PRISM_EXIT_AFTER").is_none() {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress");
    if s.frame < WARMUP {
        return;
    }
    if let Some(shot) = SHOTS.get(s.shot) {
        if s.since == 0 {
            probe.1.0 = looks.0[shot.look].clone();
            **sun = sun_at(shot.sun);
        }
        s.since += 1;
        if s.since == SETTLE && !s.requested {
            caps.request(&mut commands, shot.name);
            s.requested = true;
        }
        if s.requested && caps.get(shot.name).is_some() {
            s.shot += 1;
            s.since = 0;
            s.requested = false;
        }
        return;
    }
    let get = |n: &str| caps.get(n).expect("every shot was taken");
    let (model, reference, hand, nodes, turned) =
        (get("model"), get("ref"), get("hand"), get("nodes"), get("turned"));
    let (bad_model, total) = differing(model, reference);
    let (bad_light, _) = differing(hand, nodes);
    let (bad_hand_model, _) = differing(model, hand);
    let cam = (camera.0, camera.1);
    let center = probe.0.translation;
    let (ll, lr) = left_right(cam, &window, nodes, center, R);
    let (tl, tr) = left_right(cam, &window, turned, center, R);
    let tones = distinct_tones(cam, &window, nodes, center, R);
    let follows = ll > lr + 0.02 && tr > tl + 0.02;
    let ok = bad_model == 0 && bad_light == 0 && bad_hand_model > 0 && follows && tones < 64;
    s.result = Some((
        ok,
        format!(
            "Toon chosen on the output vs the hand-written model: {bad_model} of {total} pixels \
             differ (exact); the light as nodes vs the hand-written light: {bad_light} differ \
             (exact); the model and the hand-written light are different looks ({bad_hand_model} px \
             apart); sun from the left: left {ll:.3} right {lr:.3}, turned to the right: left {tl:.3} \
             right {tr:.3}; {tones} tones across the sphere"
        ),
    ));
}
