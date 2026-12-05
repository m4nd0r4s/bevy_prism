//! Light models **authored as nodes** (`.pgraph`, Phase 6): `light()` and `ambient()` written as a
//! graph, under a moving key light and a point light.
//!
//! | Sphere | The light |
//! |---|---|
//! | `painterly` | `lights/painterly.pgraph`: a wrapped diffuse that is quantized and blended back, warm in the light and cool in the shade, a soft shadow edge and a hemisphere ambient |
//! | `rim` | `lights/rim_standard.pgraph`: `StandardLight` (Bevy's PBR) plus a Fresnel rim on the lit side, and `StandardAmbient` |
//! | `lit_graph` | `lights/standard.pgraph`: nothing but `StandardLight` and `StandardAmbient` |
//! | `lit_ref` | the same material with `model: Lit` |
//!
//! Each light is a `kind: Light` graph, so any number of materials can share it; its properties
//! (`warm`, `cool`, `bands`, `rim_power`, ..) join each material's layout.
//!
//! The check (`PRISM_EXIT_AFTER`) puts the key light on the left, then on the right, and asserts
//! by pixels that **each sphere is lit on the side the light is on**, and swaps a probe sphere
//! between `lit_graph` and `lit_ref` under the same lights: the plain `StandardLight` graph draws
//! `Lit`'s pixels (0 differing). The key light orbits by itself; arrow keys move it.
//!
//!   cargo run -p bevy_prism --example graph_lights
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example graph_lights   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin,
};
use bevy_prism::prelude::*;

#[path = "support/graph_probe.rs"]
mod graph_probe;
use graph_probe::{differing, left_right};

const R: f32 = 0.8;
const NAMES: [&str; 4] = ["painterly", "rim", "lit_graph", "lit_ref"];

#[derive(Resource)]
struct Looks(Vec<Handle<DynamicSurfaceMaterial>>);

#[derive(Component)]
struct Probe;

#[derive(Component)]
struct Key;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — graph_lights".into(),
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
        .add_systems(Update, (move_the_key_light, verify))
        .run()
}

fn x_of(i: usize) -> f32 {
    (i as f32 - 1.5) * 2.4
}

/// The key light, from the left (`-1`) or the right (`+1`) and above.
fn key_at(side: f32) -> Transform {
    Transform::from_xyz(5.5 * side, 4.0, 3.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y)
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let looks = Looks(
        NAMES.iter().map(|n| server.load(format!("materials/graph_lights/{n}.pgraph"))).collect(),
    );
    let sphere = meshes.add(Sphere::new(R).mesh().uv(64, 32));
    for (i, h) in looks.0.iter().enumerate() {
        commands.spawn((
            Mesh3d(sphere.clone()),
            DynamicMaterial3d(h.clone()),
            Transform::from_xyz(x_of(i), R, -0.6),
        ));
    }
    commands.spawn((
        Probe,
        Mesh3d(sphere),
        DynamicMaterial3d(looks.0[2].clone()),
        Transform::from_xyz(0.0, R, 2.4),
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
        Key,
        DirectionalLight {
            illuminance: 9000.0,
            color: Color::srgb(1.0, 0.96, 0.88),
            shadow_maps_enabled: true,
            ..default()
        },
        key_at(-1.0),
    ));
    // A point light, above the middle: a second light for `light()` to be called for.
    commands.spawn((
        PointLight {
            intensity: 350_000.0,
            range: 20.0,
            color: Color::srgb(1.0, 0.8, 0.6),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(0.0, 3.4, 3.6),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 0.62, ..default() }),
        Transform::from_xyz(0.0, 3.4, 9.2).looking_at(Vec3::new(0.0, 0.6, 0.6), Vec3::Y),
    ));
}

/// The key light sweeps from the left to the right and back every 12 s (still under
/// `PRISM_EXIT_AFTER`, where the check places it); the arrow keys move it by hand.
fn move_the_key_light(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut key: Single<&mut Transform, With<Key>>,
    mut hand: Local<f32>,
) {
    if std::env::var_os("PRISM_EXIT_AFTER").is_some() {
        return;
    }
    *hand += (f32::from(keys.pressed(KeyCode::ArrowRight))
        - f32::from(keys.pressed(KeyCode::ArrowLeft)))
        * time.delta_secs();
    let side = (time.elapsed_secs() * std::f32::consts::TAU / 12.0).sin() + *hand;
    **key = key_at(side.clamp(-1.4, 1.4));
}

const WARMUP: u32 = 70;
const SETTLE: u32 = 4;

struct Shot {
    name: &'static str,
    /// Index into [`NAMES`] for the probe.
    look: usize,
    side: f32,
}

const SHOTS: [Shot; 3] = [
    Shot { name: "left", look: 2, side: -1.0 },
    Shot { name: "left_ref", look: 3, side: -1.0 },
    Shot { name: "right", look: 2, side: 1.0 },
];

#[derive(Default)]
struct Verify {
    frame: u32,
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
    mut probe: Single<&mut DynamicMaterial3d, With<Probe>>,
    mut key: Single<&mut Transform, With<Key>>,
    mut s: Local<Verify>,
) {
    // Only under PRISM_EXIT_AFTER: the check swaps the probe's material and places the key light.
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
            probe.0 = looks.0[shot.look].clone();
            **key = key_at(shot.side);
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
    let (left, left_ref, right) = (get("left"), get("left_ref"), get("right"));
    let (bad, total) = differing(left, left_ref);
    let cam = (camera.0, camera.1);
    let mut report = String::new();
    let mut responds = true;
    for (i, name) in NAMES.iter().enumerate() {
        let center = Vec3::new(x_of(i), R, -0.6);
        let (ll, lr) = left_right(cam, &window, left, center, R);
        let (rl, rr) = left_right(cam, &window, right, center, R);
        // Lit on the left with the light on the left, and on the right with the light on the right.
        let ok = ll > lr + 0.01 && rr > rl + 0.01;
        responds &= ok;
        report.push_str(&format!(
            "{name}: light left {ll:.2}|{lr:.2}, right {rl:.2}|{rr:.2}{}; ",
            if ok { "" } else { " (does not follow)" }
        ));
    }
    let ok = bad == 0 && responds;
    s.result = Some((
        ok,
        format!(
            "StandardLight graph vs Lit under the same lights: {bad} of {total} pixels differ \
             (exact); {report}each sphere is lit on the side of the key light = {responds}"
        ),
    ));
}
