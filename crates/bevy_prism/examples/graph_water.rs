//! Water built **in the shader graph** (Phase 6, `docs/shader-graph-proposal.md` §6): the lake of
//! `water`, with the left half drawn by the hand-written `water.wesl` and the right half by
//! `materials/graph_water.pgraph` (76 nodes and a `wave` subgraph, no WESL, no Rust type).
//!
//! What the graph uses that a surface graph rarely does:
//!
//! - **`VertexOutput`** displaces the surface with the three waves of `water.wesl` (the `wave`
//!   subgraph is its `wave()` function, line for line) and writes the analytic normal;
//! - a **`Varying`** carries the wave height to the fragment chain (crest light; the
//!   `debug_height` variant shows it as a grey);
//! - the **`bevy_prism::scene`** nodes: the depth fade is `depth_linear` minus
//!   `fragment_depth_linear` (both `@requires(reads = depth)`, collected into the compile's
//!   requirements), and `color` reads what is behind the water through the setting
//!   **`reads_scene_color`** (the camera has `ScreenSpaceTransmission`, `prepass: false` keeps the
//!   depth read the bottom's).
//!
//! The check (`PRISM_EXIT_AFTER`, still camera, time stepped 1/120 s a frame):
//!
//! 1. **the wave height at a probe point**: with `debug_height` on, the grey of the water at twelve
//!    points (by rank: the tone mapping bends the grey, not its order) follows the height `water.wesl`'s `waves()` gives there (a Rust copy of it), at two
//!    moments, and it moves between them;
//! 2. **the depth fade**: the shallow water at the shore is lighter and greener than the deep
//!    water, as `water.wesl`'s is, and raising `fade_distance` turns the deep water shallow;
//! 3. **the scene colour**: the submerged part of the red buoy shows up red through the water.
//!
//!   cargo run --release -p bevy_prism --example graph_water
//!   PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example graph_water   # prints PASS
use std::time::Duration;

use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::pbr::ScreenSpaceTransmission;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    mean_color, world_to_capture,
};
use bevy_prism::prelude::*;

#[path = "support/water_scene.rs"]
mod water_scene;
use water_scene::{BUOY, BUOY_R, SKY, spawn_shore};

/// The hand-written water of the `water` example (`materials/water.wesl`).
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/water.wesl",
    features(transmission),
    prepass = false,
    shadows = false,
    render_method = Forward
)]
struct Water {
    #[param]
    shallow: LinearRgba,
    #[param]
    deep: LinearRgba,
    #[param]
    foam: LinearRgba,
    #[param]
    wave_amp: f32,
    #[param]
    fade_distance: f32,
}

const GRAPH: &str = "materials/graph_water.pgraph";
const WAVE_AMP: f32 = 0.07;

#[derive(Resource)]
struct Looks {
    graph: Handle<DynamicSurfaceMaterial>,
}

/// One half of the lake.
#[derive(Component)]
struct Half;

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/120 s a frame: the waves in the captures do not depend on
    // the screen's frame rate.
    if scripted() {
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 120.0,
        )));
    }
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — graph_water".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
        DynamicSurfaceMaterialPlugin,
    ))
    .add_surface_material::<Water>()
    .insert_resource(ClearColor(SKY))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.75, 0.85, 1.0),
        brightness: 700.0,
        ..default()
    })
    .add_systems(Startup, setup)
    .add_systems(Update, verify)
    .insert_resource(record_preset())
    .run()
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut waters: ResMut<Assets<Water>>,
) {
    spawn_shore(&mut commands, &mut meshes, &mut standard);
    let code = waters.add(Water {
        shallow: LinearRgba::rgb(0.7, 0.95, 0.88),
        deep: LinearRgba::rgb(0.01, 0.06, 0.09),
        foam: LinearRgba::rgb(0.9, 0.95, 1.0),
        wave_amp: WAVE_AMP,
        fade_distance: 2.2,
    });
    let graph: Handle<DynamicSurfaceMaterial> = server.load(GRAPH);
    // Two halves of the lake, 24 x 48 m each: the hand-written water on the left and the graph on
    // the right; under the check both draw the same way, one look after the other.
    let half = meshes.add(Plane3d::default().mesh().size(24.0, 48.0).subdivisions(160));
    for x in [-12.0, 12.0] {
        let e = commands.spawn((Half, Mesh3d(half.clone()), Transform::from_xyz(x, 0.0, 0.0))).id();
        if x < 0.0 || scripted() {
            commands.entity(e).insert(MeshMaterial3d(code.clone()));
        } else {
            commands.entity(e).insert(DynamicMaterial3d(graph.clone()));
        }
    }
    commands.insert_resource(Looks { graph });

    commands.spawn((
        DirectionalLight {
            illuminance: 18_000.0,
            color: Color::srgb(1.0, 0.94, 0.85),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(8.0, 9.0, -6.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 50.0, ..default() }.build(),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(-1.0, 5.5, 15.5).looking_at(Vec3::new(0.0, -0.5, 2.0), Vec3::Y),
        Msaa::Off,
        DepthPrepass,
        // The code water refracts with it; the graph's `reads_scene_color` reads the same copy.
        ScreenSpaceTransmission::default(),
        DistanceFog {
            color: SKY,
            falloff: FogFalloff::Linear { start: 25.0, end: 80.0 },
            ..default()
        },
    ));
}

// ---- the check ----

/// The waves of `water.wesl`, in Rust: `(direction, wavelength, speed, weight)`.
const WAVES: [((f32, f32), f32, f32, f32); 3] =
    [((1.0, 0.3), 7.0, 1.2, 1.0), ((-0.4, 1.0), 4.3, 0.9, 0.6), ((0.7, -0.8), 2.1, 0.7, 0.3)];

/// `waves(p, t) * wave_amp` of `water.wesl`, the height only.
fn wave_height(x: f32, z: f32, t: f32) -> f32 {
    let mut h = 0.0;
    for ((dx, dz), len, speed, weight) in WAVES {
        let k = std::f32::consts::TAU / len;
        let l = (dx * dx + dz * dz).sqrt();
        let phase = k * ((dx * x + dz * z) / l) - t * speed * k;
        h += phase.sin() * weight;
    }
    h * WAVE_AMP
}

/// Points on the open water, away from everything that stands in it.
const PROBES: [(f32, f32); 12] = [
    (-6.0, -2.0),
    (-4.0, -1.0),
    (-1.5, -3.5),
    (0.5, -1.0),
    (2.5, -4.5),
    (-6.5, 6.0),
    (6.0, 0.0),
    (-5.0, 3.0),
    (-2.0, 1.0),
    (0.0, 3.5),
    (2.0, 5.0),
    (-3.5, -5.5),
];

#[derive(Default)]
struct Verify {
    frame: u32,
    /// `Time::elapsed_secs` when each capture was requested.
    at: Vec<(&'static str, f32)>,
    result: Option<(bool, String)>,
}

/// Script frames: when each look starts and when its capture is requested.
const SHOT_CODE: u32 = 90;
const GRAPH_ON: u32 = 100;
const SHOT_GRAPH: u32 = 160;
const DEBUG_ON: u32 = 170;
const SHOT_H1: u32 = 215;
const SHOT_H2: u32 = 245;
const FAR_ON: u32 = 255;
const SHOT_FAR: u32 = 300;

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    time: Res<Time>,
    looks: Res<Looks>,
    mut mats: ResMut<Assets<DynamicSurfaceMaterial>>,
    halves: Query<Entity, With<Half>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut s: Local<Verify>,
) {
    if !scripted() {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress".to_string());
    let now = time.elapsed_secs();
    let shot =
        |name: &'static str, s: &mut Verify, caps: &mut ExampleCaptures, c: &mut Commands| {
            caps.request(c, name);
            s.at.push((name, now));
        };
    match s.frame {
        SHOT_CODE => shot("code", &mut s, &mut caps, &mut commands),
        GRAPH_ON => {
            for e in &halves {
                commands
                    .entity(e)
                    .remove::<MeshMaterial3d<Water>>()
                    .insert(DynamicMaterial3d(looks.graph.clone()));
            }
        }
        SHOT_GRAPH => shot("graph", &mut s, &mut caps, &mut commands),
        DEBUG_ON => {
            if let Some(mut m) = mats.get_mut(&looks.graph) {
                let _ = m.set_variant("debug_height", true);
            }
        }
        SHOT_H1 => shot("h1", &mut s, &mut caps, &mut commands),
        SHOT_H2 => shot("h2", &mut s, &mut caps, &mut commands),
        FAR_ON => {
            if let Some(mut m) = mats.get_mut(&looks.graph) {
                let _ = m.set_variant("debug_height", false);
                let _ = m.set("fade_distance", 20.0f32);
            }
        }
        SHOT_FAR => shot("far", &mut s, &mut caps, &mut commands),
        _ => {}
    }
    let (Some(code), Some(graph), Some(h1), Some(h2), Some(far)) =
        (caps.get("code"), caps.get("graph"), caps.get("h1"), caps.get("h2"), caps.get("far"))
    else {
        return;
    };
    let cam = (camera.0, camera.1);
    let t_of = |name: &str| s.at.iter().find(|(n, _)| *n == name).map_or(0.0, |(_, t)| *t);
    let r = code.width() as f32 * 0.003;
    let at = |img: &Image, p: Vec3| {
        mean_color(img, world_to_capture(cam, &window, img, p).unwrap_or(Vec2::NAN), r)
    };
    // 1. The wave height: the grey of the debug view against `water.wesl`'s formula.
    let grey = |c: LinearRgba| (c.red + c.green + c.blue) / 3.0;
    let mut corr = [0.0f32; 2];
    let mut grids: Vec<Vec<f32>> = Vec::new();
    for (i, (img, name)) in [(h1, "h1"), (h2, "h2")].into_iter().enumerate() {
        let t = t_of(name);
        let (mut hs, mut gs) = (Vec::new(), Vec::new());
        for (x, z) in PROBES {
            let h = wave_height(x, z, t);
            hs.push(h);
            gs.push(grey(at(img, Vec3::new(x, h, z))));
        }
        corr[i] = spearman(&hs, &gs);
        grids.push(gs);
    }
    let moved: f32 = grids[0].iter().zip(&grids[1]).map(|(a, b)| (a - b).abs()).sum::<f32>()
        / PROBES.len() as f32;
    // 2. The depth fade, in the graph's picture and in the hand-written one.
    let deep = Vec3::new(0.5, 0.0, -1.0);
    let shallow = Vec3::new(-6.0, 0.0, 8.6);
    let (gd, gs) = (at(graph, deep), at(graph, shallow));
    let (cd, cs) = (at(code, deep), at(code, shallow));
    let fade_ok = gs.green > 1.5 * gd.green && cs.green > 1.5 * cd.green;
    let far_deep = at(far, deep);
    let far_ok = far_deep.green > 2.0 * gd.green;
    // 3. The scene colour: the submerged part of the buoy, seen through the graph's water.
    let to_cam = (camera.1.translation() - BUOY).normalize();
    let side = Vec3::new(to_cam.x, 0.0, to_cam.z).normalize();
    let under = BUOY + side * (BUOY_R * 0.75) - Vec3::Y * 0.12;
    let cu = at(graph, under);
    let red = cu.red > 1.4 * cu.green && cu.red > 1.4 * cu.blue;
    let ok = corr[0] > 0.95 && corr[1] > 0.95 && moved > 0.003 && fade_ok && far_ok && red;
    s.result = Some((
        ok,
        format!(
            "wave height at 12 probes: correlation {:.3} and {:.3}, the grey moved {moved:.3} \
             between them; depth fade (green, shallow vs deep): graph {:.3} vs {:.3}, \
             water.wesl {:.3} vs {:.3}, fade_distance 20 lifts the deep water to {:.3}; \
             submerged buoy through the scene colour: rgb ({:.2}, {:.2}, {:.2})",
            corr[0],
            corr[1],
            gs.green,
            gd.green,
            cs.green,
            cd.green,
            far_deep.green,
            cu.red,
            cu.green,
            cu.blue
        ),
    ));
}

/// Rank correlation: the tone mapping bends the grey, but it keeps its order.
fn spearman(a: &[f32], b: &[f32]) -> f32 {
    let ranks = |v: &[f32]| -> Vec<f32> {
        let mut idx: Vec<usize> = (0..v.len()).collect();
        idx.sort_by(|&i, &j| v[i].total_cmp(&v[j]));
        let mut r = vec![0.0; v.len()];
        for (rank, i) in idx.into_iter().enumerate() {
            r[i] = rank as f32;
        }
        r
    };
    pearson(&ranks(a), &ranks(b))
}

fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    sab / (saa.sqrt() * sbb.sqrt()).max(1e-9)
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(8.0).warmup(1.0).xfade(1.5).orbit(
        Vec3::new(0.0, -0.5, 2.0),
        13.5,
        6.0,
        -4.2,
        14.0,
    )
}
