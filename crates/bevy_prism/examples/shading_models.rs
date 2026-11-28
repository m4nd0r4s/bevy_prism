//! Shading models (Phase 5, `light@1` contract): five spheres with the **same** `surface()` and
//! five lighting models — `Lit` (Bevy's PBR), `Custom` (a user `light()`: half-Lambert +
//! the `light_std` specular) and the built-in `Toon`, `Foliage` and `Cloth`
//! (`#[material(model = Toon)]`, parameters in `Surface.custom`). A directional and a point light
//! with shadows; the point light orbits.
//!
//!   cargo run -p bevy_prism --example shading_models
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example shading_models   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
    world_to_capture,
};
use bevy_prism::prelude::*;

macro_rules! shading_material {
    ($ty:ident, $shader:literal, $model:ident) => {
        #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
        #[material(shader = $shader, model = $model)]
        struct $ty {
            #[param]
            tint: LinearRgba,
            #[param]
            roughness: f32,
            /// `Surface.custom`: parameters of the built-in shading model (0 = defaults).
            #[param]
            custom: Vec4,
        }
    };
}

shading_material!(ShadingLit, "materials/shading/lit.wesl", Lit);
shading_material!(ShadingCustom, "materials/shading/custom.wesl", Custom);
shading_material!(ShadingToon, "materials/shading/toon.wesl", Toon);
shading_material!(ShadingFoliage, "materials/shading/foliage.wesl", Foliage);
shading_material!(ShadingCloth, "materials/shading/cloth.wesl", Cloth);

const MODELS: [&str; 5] = ["Lit", "Custom", "Toon", "Foliage", "Cloth"];
const R: f32 = 0.8;
const SHOT: u32 = 90;

#[derive(Component)]
struct Orbit;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — shading_models".into(),
                    resolution: (1200, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
        ))
        .add_surface_material::<ShadingLit>()
        .add_surface_material::<ShadingCustom>()
        .add_surface_material::<ShadingToon>()
        .add_surface_material::<ShadingFoliage>()
        .add_surface_material::<ShadingCloth>()
        .add_systems(Startup, setup)
        .add_systems(Update, (orbit, verify))
        .run()
}

fn x_of(i: usize) -> f32 {
    (i as f32 - 2.0) * 1.9
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, world_assets: WorldAssets) {
    let WorldAssets { mut lit, mut custom, mut toon, mut foliage, mut cloth, mut standard } =
        world_assets;
    let sphere = meshes.add(Sphere::new(R).mesh().uv(64, 32));
    let tint = LinearRgba::rgb(0.75, 0.32, 0.18);
    let mut spawn = |i: usize, m: &mut dyn FnMut(&mut EntityCommands)| {
        let mut e = commands.spawn((Mesh3d(sphere.clone()), Transform::from_xyz(x_of(i), R, 0.0)));
        m(&mut e);
    };
    let (roughness, zero) = (0.45, Vec4::ZERO);
    spawn(0, &mut |e| {
        e.insert(MeshMaterial3d(lit.add(ShadingLit { tint, roughness, custom: zero })));
    });
    spawn(1, &mut |e| {
        e.insert(MeshMaterial3d(custom.add(ShadingCustom { tint, roughness, custom: zero })));
    });
    // Toon: 3 bands, highlight 0.04, rim 0.6, edge 0.08.
    let toon_params = Vec4::new(3.0, 0.04, 0.6, 0.08);
    spawn(2, &mut |e| {
        e.insert(MeshMaterial3d(toon.add(ShadingToon { tint, roughness, custom: toon_params })));
    });
    spawn(3, &mut |e| {
        e.insert(MeshMaterial3d(foliage.add(ShadingFoliage { tint, roughness, custom: zero })));
    });
    spawn(4, &mut |e| {
        e.insert(MeshMaterial3d(cloth.add(ShadingCloth { tint, roughness, custom: zero })));
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.33, 0.36),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 6000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(-3.0, 6.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Orbit,
        PointLight {
            intensity: 1.5e6,
            range: 30.0,
            shadow_maps_enabled: true,
            color: Color::srgb(1.0, 0.85, 0.7),
            ..default()
        },
        Transform::from_xyz(4.0, 4.0, 0.0),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 0.62, ..default() }),
        Transform::from_xyz(0.0, 3.0, 9.5).looking_at(Vec3::new(0.0, 0.6, 0.0), Vec3::Y),
    ));
}

#[derive(bevy::ecs::system::SystemParam)]
struct WorldAssets<'w> {
    lit: ResMut<'w, Assets<ShadingLit>>,
    custom: ResMut<'w, Assets<ShadingCustom>>,
    toon: ResMut<'w, Assets<ShadingToon>>,
    foliage: ResMut<'w, Assets<ShadingFoliage>>,
    cloth: ResMut<'w, Assets<ShadingCloth>>,
    standard: ResMut<'w, Assets<StandardMaterial>>,
}

/// The point light makes one full orbit every 10 s (still under `PRISM_EXIT_AFTER`, so the capture
/// is stable).
fn orbit(time: Res<Time>, mut light: Single<&mut Transform, With<Orbit>>) {
    let t = if std::env::var_os("PRISM_EXIT_AFTER").is_some() { 0.0 } else { time.elapsed_secs() };
    let a = t * std::f32::consts::TAU / 10.0;
    light.translation = Vec3::new(5.0 * a.cos(), 3.5, 3.0 + 2.0 * a.sin());
}

/// Distinct colors in a vertical column of the sphere (1/255 steps in sRGB).
fn distinct_colors(img: &Image, top: Vec2, bottom: Vec2) -> usize {
    let mut seen = std::collections::HashSet::new();
    let n = (bottom.y - top.y).abs().max(1.0) as i32;
    for k in 0..n {
        let p = top.lerp(bottom, k as f32 / n as f32);
        if let Ok(c) = img.get_color_at(p.x as u32, p.y as u32) {
            let s = c.to_srgba();
            seen.insert([s.red, s.green, s.blue].map(|v| (v * 255.0).round() as u8));
        }
    }
    seen.len()
}

/// PASS: the five modules loaded, the five models give different colors with the same
/// `surface()`, and `Toon` has far fewer tones than `Lit` in a column of the sphere (bands).
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    assets: Res<AssetServer>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut frame: Local<u32>,
) {
    *frame += 1;
    let loaded = ["lit", "custom", "toon", "foliage", "cloth"].iter().all(|m| {
        let h = assets.load::<Shader>(format!("materials/shading/{m}.wesl"));
        assets.is_loaded_with_dependencies(&h)
    });
    if *frame == SHOT {
        caps.request(&mut commands, "models");
    }
    let Some(img) = caps.get("models") else {
        check.set(false, format!("waiting for the capture (modules loaded = {loaded})"));
        return;
    };
    let cam = (camera.0, camera.1);
    let px = |p: Vec3| world_to_capture(cam, &window, img, p).unwrap_or(Vec2::NAN);
    let r = img.width() as f32 * 0.012;
    // A lit point, in front of and above the center of each sphere.
    let colors: Vec<LinearRgba> =
        (0..5).map(|i| mean_color(img, px(Vec3::new(x_of(i) - 0.2, R + 0.35, 0.6)), r)).collect();
    let dist = |a: LinearRgba, b: LinearRgba| {
        (a.red - b.red).abs() + (a.green - b.green).abs() + (a.blue - b.blue).abs()
    };
    let mut min_pair = (f32::MAX, 0, 0);
    for i in 0..5 {
        for j in i + 1..5 {
            let d = dist(colors[i], colors[j]);
            if d < min_pair.0 {
                min_pair = (d, i, j);
            }
        }
    }
    let column = |i: usize| {
        let c = Vec3::new(x_of(i), R, 0.0);
        distinct_colors(img, px(c + Vec3::Y * R * 0.85), px(c - Vec3::Y * R * 0.85))
    };
    let (lit_tones, toon_tones) = (column(0), column(2));
    let ok = loaded && min_pair.0 > 0.01 && toon_tones * 2 < lit_tones;
    check.set(
        ok,
        format!(
            "modules loaded = {loaded}; smallest difference between models {:.3} ({} × {}); tones \
             in a column: Lit {lit_tones}, Toon {toon_tones}",
            min_pair.0, MODELS[min_pair.1], MODELS[min_pair.2]
        ),
    );
}
