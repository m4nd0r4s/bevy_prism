//! Simple water (prism-aov.19): a `Water` surface material with waves in `vertex()` (three
//! directional waves with an analytic normal), specular transmission (`features(transmission)`: the
//! bottom and the submerged objects show up refracted) and **depth fade**: the color and the
//! transmission depend on how much water lies between the surface and the bottom, read from the
//! prepass depth with the minimal `bevy_prism::scene` module (`scene_depth_linear` −
//! `fragment_depth_linear`). Foam shows up where the water is shallow (shoreline, around objects).
//!
//! Camera requirements: `ScreenSpaceTransmission` (scene refraction; without it Bevy only refracts
//! the environment map), `DepthPrepass` and `Msaa::Off` (depth fade); on the material, `prepass =
//! false` (the depth read must be the bottom's, not the water's own).
//!
//! Check (`PRISM_EXIT_AFTER`, still camera): the water moves (two captures differ in the water and
//! not in the sky), the shallow water at the shore is lighter/greener than the deep water, and the
//! submerged part of the red buoy shows up red through the water (transmission).
//!
//!   cargo run --release -p bevy_prism --example water
//!   PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example water   # exits and prints PASS
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::VertexAttributeValues;
use bevy::pbr::ScreenSpaceTransmission;
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    mean_color, world_to_capture,
};
use bevy_prism::prelude::*;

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
    /// Wave amplitude (m).
    #[param]
    wave_amp: f32,
    /// Depth (m) at which the water becomes "deep".
    #[param]
    fade_distance: f32,
}

const SKY: Color = Color::srgb(0.6, 0.74, 0.9);
/// Red buoy, half submerged (center at the waterline).
const BUOY: Vec3 = Vec3::new(-2.6, 0.0, 5.2);
const BUOY_R: f32 = 0.9;

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/120 s per frame: the wave phase in the captures does not
    // depend on the screen's frame rate (120 Hz unlocked, 60 Hz locked).
    if std::env::var_os("PRISM_EXIT_AFTER").is_some() {
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 120.0,
        )));
    }
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — water".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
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

/// Lake bottom: a basin that rises above the water ~13 m from the center.
fn ground_height(x: f32, z: f32) -> f32 {
    let r = (x * x + z * z * 1.4).sqrt();
    let t = ((r - 3.0) / 14.0).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    -3.2 + 4.4 * s + 0.25 * (x * 0.7).sin() * (z * 0.5).cos() + 0.12 * (x * 1.9 + z * 1.3).sin()
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut waters: ResMut<Assets<Water>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let mut mat = |c: Color, rough: f32| {
        standard.add(StandardMaterial { base_color: c, perceptual_roughness: rough, ..default() })
    };
    // Bottom and shores.
    let mut ground = Plane3d::default().mesh().size(90.0, 90.0).subdivisions(180).build();
    if let Some(VertexAttributeValues::Float32x3(pos)) =
        ground.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in pos.iter_mut() {
            p[1] = ground_height(p[0], p[2]);
        }
    }
    // Color by height (vertex color): bottom, shore sand and grass above.
    let colors: Vec<[f32; 4]> = match ground.attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(VertexAttributeValues::Float32x3(pos)) => pos
            .iter()
            .map(|p| {
                let y = p[1];
                let bottom = Vec3::new(0.42, 0.36, 0.26);
                let sand = Vec3::new(0.8, 0.7, 0.5);
                let grass = Vec3::new(0.2, 0.32, 0.09);
                let t = ((y + 0.6) / 0.6).clamp(0.0, 1.0);
                let g = ((y - 0.45) / 0.35).clamp(0.0, 1.0);
                let c = bottom.lerp(sand, t).lerp(grass, g);
                [c.x, c.y, c.z, 1.0]
            })
            .collect(),
        _ => unreachable!(),
    };
    ground.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    ground.compute_normals();
    commands.spawn((Mesh3d(meshes.add(ground)), MeshMaterial3d(mat(Color::WHITE, 0.95))));

    // Partially submerged objects.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(BUOY_R).mesh().uv(48, 24))),
        MeshMaterial3d(mat(Color::srgb(0.85, 0.1, 0.06), 0.35)),
        Transform::from_translation(BUOY),
    ));
    let stone = mat(Color::srgb(0.55, 0.52, 0.47), 0.85);
    for (x, z, h, r) in [(3.2, 2.0, 2.2, 0.55), (5.0, 3.6, 1.4, 0.45), (1.2, -2.5, 3.0, 0.7)] {
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(r, 6.0))),
            MeshMaterial3d(stone.clone()),
            Transform::from_xyz(x, h - 3.0, z),
        ));
    }
    let rock = meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap());
    for (x, z, y, s) in [(-5.5, 1.0, -0.6, 1.2), (0.4, 6.4, -0.9, 1.1), (-0.8, 2.6, -1.7, 1.0)] {
        commands.spawn((
            Mesh3d(rock.clone()),
            MeshMaterial3d(stone.clone()),
            Transform::from_xyz(x, y, z).with_scale(Vec3::new(s * 1.4, s, s)),
        ));
    }
    // A wooden pier sticking out from the shore.
    let wood = mat(Color::srgb(0.38, 0.25, 0.15), 0.7);
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.6, 0.15, 7.0))),
        MeshMaterial3d(wood.clone()),
        Transform::from_xyz(8.0, 0.55, 3.0).with_rotation(Quat::from_rotation_y(-0.5)),
    ));
    for k in 0..4 {
        let along = Quat::from_rotation_y(-0.5) * Vec3::new(0.0, 0.0, -3.0 + 2.0 * k as f32);
        for side in [-0.7, 0.7] {
            let off = Quat::from_rotation_y(-0.5) * Vec3::new(side, 0.0, 0.0);
            let p = Vec3::new(8.0, -1.0, 3.0) + along + off;
            commands.spawn((
                Mesh3d(meshes.add(Cylinder::new(0.09, 3.2))),
                MeshMaterial3d(wood.clone()),
                Transform::from_translation(p),
            ));
        }
    }

    // The water: a subdivided plane (the waves are vertex displacement).
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(48.0, 48.0).subdivisions(240))),
        MeshMaterial3d(waters.add(Water {
            shallow: LinearRgba::rgb(0.7, 0.95, 0.88),
            deep: LinearRgba::rgb(0.01, 0.06, 0.09),
            foam: LinearRgba::rgb(0.9, 0.95, 1.0),
            wave_amp: 0.07,
            fade_distance: 2.2,
        })),
    ));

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
        // Without this, transmission only refracts the environment map (none here): the water would
        // come out black.
        ScreenSpaceTransmission::default(),
        DistanceFog {
            color: SKY,
            falloff: FogFalloff::Linear { start: 25.0, end: 80.0 },
            ..default()
        },
    ));
}

const SHOT_A: u32 = 120;
const SHOT_B: u32 = 160;

#[derive(Default)]
struct Verify {
    frame: u32,
    result: Option<(bool, String)>,
}

fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    assets: Res<AssetServer>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut s: Local<Verify>,
) {
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    let module = assets.load::<Shader>("materials/water.wesl");
    let loaded = assets.is_loaded_with_dependencies(&module);
    check.set(false, format!("check in progress (module loaded = {loaded})"));
    match s.frame {
        SHOT_A => caps.request(&mut commands, "a"),
        SHOT_B => caps.request(&mut commands, "b"),
        _ => {}
    }
    let (Some(a), Some(b)) = (caps.get("a"), caps.get("b")) else { return };
    let cam = (camera.0, camera.1);
    let px = |p: Vec3| world_to_capture(cam, &window, a, p).unwrap_or(Vec2::NAN);
    let r = a.width() as f32 * 0.008;
    let at = |img: &Image, p: Vec3| mean_color(img, px(p), r);
    let diff = |p: LinearRgba, q: LinearRgba| {
        (p.red - q.red).abs() + (p.green - q.green).abs() + (p.blue - q.blue).abs()
    };
    // Deep water in the center, shallow near the front shore, and the submerged part of the buoy
    // (seen through the water, just below the waterline, on the camera side).
    let deep = Vec3::new(0.5, 0.0, -1.0);
    let shallow = Vec3::new(-6.0, 0.0, 8.6);
    let sky_px = Vec2::new(a.width() as f32 * 0.5, a.height() as f32 * 0.04);
    let moved = diff(at(a, deep), at(b, deep)) + diff(at(a, shallow), at(b, shallow));
    let sky_moved = diff(mean_color(a, sky_px, r), mean_color(b, sky_px, r));
    let (cd, cs) = (at(a, deep), at(a, shallow));
    let to_cam = (camera.1.translation() - BUOY).normalize();
    let side = Vec3::new(to_cam.x, 0.0, to_cam.z).normalize();
    let under = BUOY + side * (BUOY_R * 0.75) - Vec3::Y * 0.12;
    let cu = at(a, under);
    let red = cu.red > 1.4 * cu.green && cu.red > 1.4 * cu.blue;
    let shallow_ok = cs.green > 1.5 * cd.green;
    let ok = loaded && moved > 0.004 && sky_moved < 0.001 && shallow_ok && red;
    s.result = Some((
        ok,
        format!(
            "waves: the water changed {moved:.3} between captures (sky {sky_moved:.4}); depth fade: \
             shallow green {:.3} vs deep {:.3}; submerged buoy (transmission): rgb ({:.2}, {:.2}, {:.2})",
            cs.green, cd.green, cu.red, cu.green, cu.blue
        ),
    ));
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
