//! The data of a graph material (Phase 6, session G4): per-entity values, a cube texture and an
//! enum variant, all in `materials/graph_data/glaze.pgraph`, with no WESL and no Rust type.
//! One material asset draws a row of spheres; each sphere has its own `DynamicInstance` (a
//! `wetness` that makes it glossy and a `shade` that tints it) and they stay one draw. The graph
//! reflects a cube texture built in code along the normal, and `quality` (an enum read with
//! `StaticSwitchEnum`) makes the whole row metallic.
//!
//! The check: the five spheres differ from each other (their instance values), swapping the cube
//! texture changes what they reflect, and turning `quality` to `High` changes the picture.
//!
//!   cargo run -p bevy_prism --example graph_data
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example graph_data   # exits and prints PASS
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
    world_to_capture,
};
use bevy_prism::prelude::*;

const SPHERES: usize = 5;

#[derive(Resource)]
struct Scene {
    glaze: Handle<DynamicSurfaceMaterial>,
    night: Handle<Image>,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — graph_data".into(),
                    resolution: (960, 540).into(),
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

/// A cube texture of vertical gradients: `top` above, `bottom` below, the horizon between.
fn sky_cube(top: Vec3, bottom: Vec3) -> Image {
    let n = 16u32;
    let mut data = Vec::new();
    // The faces are +X, -X, +Y, -Y, +Z, -Z.
    for face in 0..6u32 {
        for y in 0..n {
            for _ in 0..n {
                let t = match face {
                    2 => 1.0,
                    3 => 0.0,
                    _ => 1.0 - y as f32 / (n - 1) as f32,
                };
                let c = bottom.lerp(top, t);
                data.extend_from_slice(&[
                    (c.x * 255.0) as u8,
                    (c.y * 255.0) as u8,
                    (c.z * 255.0) as u8,
                    255,
                ]);
            }
        }
    }
    let mut img = Image::new(
        Extent3d { width: n, height: n, depth_or_array_layers: 6 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    img.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    img
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let day = images.add(sky_cube(Vec3::new(0.35, 0.6, 1.0), Vec3::new(0.95, 0.9, 0.8)));
    let night = images.add(sky_cube(Vec3::new(0.9, 0.3, 0.1), Vec3::new(0.2, 0.05, 0.3)));
    // The graph owns the layout (the cube, the enum, two per-entity values).
    let glaze: Handle<DynamicSurfaceMaterial> = server.load("materials/graph_data/glaze.pgraph");
    commands.insert_resource(Scene { glaze: glaze.clone(), night });
    // The cube goes in once the graph has loaded.
    commands.insert_resource(PendingCube { glaze: glaze.clone(), day });
    let sphere = meshes.add(Sphere::new(0.75).mesh().uv(64, 32));
    for i in 0..SPHERES {
        let t = i as f32 / (SPHERES - 1) as f32;
        commands.spawn((
            Mesh3d(sphere.clone()),
            DynamicMaterial3d(glaze.clone()),
            // The values of this entity: how wet it is and the tint of its glaze.
            DynamicInstance::new().with("wetness", t).with(
                "shade",
                Vec4::new(
                    1.0 - 0.6 * t,
                    0.55 + 0.4 * (1.0 - (2.0 * t - 1.0).abs()),
                    0.4 + 0.6 * t,
                    1.0,
                ),
            ),
            Transform::from_xyz((i as f32 - 2.0) * 1.8, 0.75, 0.0),
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(16.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.3, 0.3, 0.33),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 14_000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(-3.0, 6.0, 4.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 2.2, 7.5).looking_at(Vec3::new(0.0, 0.8, 0.0), Vec3::Y),
    ));
}

#[derive(Resource)]
struct PendingCube {
    glaze: Handle<DynamicSurfaceMaterial>,
    day: Handle<Image>,
}

const SHOT_DAY: u32 = 60;
const SHOT_NIGHT: u32 = 100;
const SHOT_METAL: u32 = 140;

#[derive(Default)]
struct Verify {
    frame: u32,
    result: Option<(bool, String)>,
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    scene: Res<Scene>,
    pending: Option<Res<PendingCube>>,
    mut materials: ResMut<Assets<DynamicSurfaceMaterial>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    spheres: Query<&Transform, With<DynamicInstance>>,
    mut s: Local<Verify>,
) {
    // The cube texture is set as soon as the graph's layout is known.
    if let Some(p) = pending
        && let Some(mut m) = materials.get_mut(&p.glaze)
    {
        let _ = m.set("env", Some(p.day.clone()));
        commands.remove_resource::<PendingCube>();
    }
    // Only under PRISM_EXIT_AFTER: the check changes the material.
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
        SHOT_DAY => caps.request(&mut commands, "day"),
        f if f == SHOT_DAY + 1 => {
            if let Some(mut m) = materials.get_mut(&scene.glaze) {
                let _ = m.set("env", Some(scene.night.clone()));
            }
        }
        SHOT_NIGHT => caps.request(&mut commands, "night"),
        f if f == SHOT_NIGHT + 1 => {
            if let Some(mut m) = materials.get_mut(&scene.glaze) {
                let _ = m.set("quality", "High");
            }
        }
        SHOT_METAL => caps.request(&mut commands, "metal"),
        _ => {}
    }
    let (Some(day), Some(night), Some(metal)) =
        (caps.get("day"), caps.get("night"), caps.get("metal"))
    else {
        return;
    };
    let cam = (camera.0, camera.1);
    let colors = |img: &Image| -> Vec<LinearRgba> {
        spheres
            .iter()
            .map(|t| {
                let px =
                    world_to_capture(cam, &window, img, t.translation + Vec3::new(0.0, 0.2, 0.7))
                        .unwrap_or(Vec2::NAN);
                mean_color(img, px, img.width() as f32 * 0.01)
            })
            .collect()
    };
    let dist = |a: LinearRgba, b: LinearRgba| {
        (a.red - b.red).abs() + (a.green - b.green).abs() + (a.blue - b.blue).abs()
    };
    let (d, n, m) = (colors(day), colors(night), colors(metal));
    // Neighbouring spheres differ (their instance values), and so does each sphere across the
    // swaps (the cube, the enum).
    let apart = d.windows(2).map(|w| dist(w[0], w[1])).fold(f32::MAX, f32::min);
    let cube = d.iter().zip(&n).map(|(a, b)| dist(*a, *b)).fold(f32::MAX, f32::min);
    let quality = d.iter().zip(&m).zip(&n).map(|((_, b), c)| dist(*c, *b)).fold(f32::MAX, f32::min);
    let ok = apart > 0.03 && cube > 0.05 && quality > 0.02;
    s.result = Some((
        ok,
        format!(
            "{SPHERES} spheres, one material: neighbours differ by {apart:.3} (instance values); cube swap moves each by at least {cube:.3}; quality Low → High by at least {quality:.3}"
        ),
    ));
}
