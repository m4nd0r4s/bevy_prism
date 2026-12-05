//! The shader graph (`.pgraph`, Phase 6): a stone with moss, built **without writing WESL**. The
//! material is `materials/moss_stone_mat.mat.ron`, an instance of the graph
//! `materials/moss_stone.pgraph` (the layout, the defaults and the shader all come from the graph;
//! the `.mat.ron` only sets the texture). It is a dynamic material like any other: tweak a value
//! with `DynamicSurfaceMaterial::set`, flip the `triplanar` variant, edit the graph on disk with
//! `--features hot_reload` and the pipelines rebuild only when the generated shader text changes.
//!
//! The check is the **canary** of the graph compiler: the graph material and its hand-written twin
//! (`materials/moss_stone_ref.wesl`, written in the style of `rock.wesl`) draw the same sphere in
//! the same place, one after the other, and the two pictures must be **identical, pixel for
//! pixel**. Then `moss_amount` (a property of the graph) goes to 0 and the moss on top of the
//! stone must disappear.
//!
//!   cargo run -p bevy_prism --example graph_moss
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example graph_moss   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
    world_to_capture,
};
use bevy_prism::prelude::*;

#[derive(Resource)]
struct Looks {
    graph: Handle<DynamicSurfaceMaterial>,
    twin: Handle<DynamicSurfaceMaterial>,
}

#[derive(Component)]
struct Stone;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — graph_moss".into(),
                    resolution: (960, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            DynamicSurfaceMaterialPlugin,
            PrismExamplePlugin,
        ))
        .add_systems(Startup, setup)
        .add_systems(Update, verify)
        .run()
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    // The graph owns the layout; the twin is the same material written by hand.
    let looks = Looks {
        graph: server.load("materials/moss_stone_mat.mat.ron"),
        twin: server.load("materials/moss_stone_ref.mat.ron"),
    };
    commands.spawn((
        Stone,
        Mesh3d(meshes.add(Sphere::new(1.4).mesh().uv(96, 48))),
        DynamicMaterial3d(looks.graph.clone()),
        Transform::from_xyz(0.0, 1.4, 0.0),
    ));
    commands.insert_resource(looks);
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.33, 0.36),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 18_000.0,
            color: Color::srgb(1.0, 0.92, 0.8),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-4.0, 6.0, 3.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 2.6, 6.2).looking_at(Vec3::new(0.0, 1.3, 0.0), Vec3::Y),
    ));
}

const SHOT_GRAPH: u32 = 60;
const SHOT_TWIN: u32 = 90;
const SHOT_DRY: u32 = 130;

#[derive(Default)]
struct Verify {
    frame: u32,
    result: Option<(bool, String)>,
}

/// Pixels (RGBA) that differ between two captures of the same size, and how many there are.
fn differing(a: &Image, b: &Image) -> (usize, usize) {
    let (Some(da), Some(db)) = (a.data.as_deref(), b.data.as_deref()) else {
        return (usize::MAX, 0);
    };
    let n = da.len() / 4;
    if da.len() != db.len() {
        return (usize::MAX, n);
    }
    let bad = da
        .as_chunks::<4>()
        .0
        .iter()
        .zip(db.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count();
    (bad, n)
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    looks: Res<Looks>,
    mut graphs: ResMut<Assets<DynamicSurfaceMaterial>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut stone: Single<(&Transform, &mut DynamicMaterial3d), With<Stone>>,
    mut s: Local<Verify>,
) {
    // Only under PRISM_EXIT_AFTER: the check swaps the sphere's material.
    if std::env::var_os("PRISM_EXIT_AFTER").is_none() {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress");
    match s.frame {
        SHOT_GRAPH => caps.request(&mut commands, "graph"),
        f if f == SHOT_GRAPH + 1 => stone.1.0 = looks.twin.clone(),
        SHOT_TWIN => caps.request(&mut commands, "twin"),
        f if f == SHOT_TWIN + 1 => {
            // Back to the graph, with the moss turned off.
            stone.1.0 = looks.graph.clone();
            if let Some(mut m) = graphs.get_mut(&looks.graph) {
                let _ = m.set("moss_amount", 0.0f32);
            }
        }
        SHOT_DRY => caps.request(&mut commands, "dry"),
        _ => {}
    }
    let (Some(a), Some(b), Some(c)) = (caps.get("graph"), caps.get("twin"), caps.get("dry")) else {
        return;
    };
    let (bad, total) = differing(a, b);
    let cam = (camera.0, camera.1);
    let top = |img: &Image| {
        let p = stone.0.translation + Vec3::new(0.0, 1.4 * 0.8, 0.5);
        let px = world_to_capture(cam, &window, img, p).unwrap_or(Vec2::NAN);
        mean_color(img, px, img.width() as f32 * 0.012)
    };
    let green = |c: LinearRgba| c.green - 0.5 * (c.red + c.blue);
    let (mossy, bare) = (green(top(a)), green(top(c)));
    let ok = bad == 0 && mossy - bare > 0.004;
    s.result = Some((
        ok,
        format!(
            "graph vs hand-written twin: {bad} of {total} pixels differ (exact); moss_amount 0.6 → 0: top green {mossy:+.3} → {bare:+.3}"
        ),
    ));
}
