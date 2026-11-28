//! A derived surface material (`#[derive(SurfaceMaterial)]`): five spheres with the `Glaze`
//! material, which has `#[param]` (color, roughness, band frequency), `#[texture]` (a procedural
//! texture painted once by a Prism kernel) and `#[variant]` (`banded`: animated emissive bands,
//! in its own pipeline). A point light with shadows orbits the scene.
//! No hand-written `@binding`: the user shader (`assets/materials/surface_basic.wesl`)
//! imports `prism_generated::glaze` and only writes `surface()`.
//!
//!   cargo run -p bevy_prism --example surface_basic
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example surface_basic   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;

const TEX: u32 = 256;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/surface_basic.wesl", name = "glaze")]
struct Glaze {
    #[param]
    tint: LinearRgba,
    #[param]
    roughness: f32,
    #[param]
    stripes: f32,
    #[texture]
    pattern: Handle<Image>,
    #[variant]
    banded: bool,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/surface_basic_pattern.wesl")]
struct PaintPattern {
    #[storage_texture(write, format = "rgba8unorm")]
    canvas: GpuTexture,
    #[storage(read_write, atomic)]
    probe: GpuBuffer<u32>,
}

#[derive(Component)]
struct Orbit;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — surface_basic".into(),
                    resolution: (1200, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
        ))
        .add_surface_material::<Glaze>()
        .add_kernel::<PaintPattern>()
        .add_systems(Startup, setup)
        .add_systems(Update, (orbit, keep_width, report))
        .run()
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut glazes: ResMut<Assets<Glaze>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let pattern = gpu.storage_texture_2d((TEX, TEX), TextureFormat::Rgba8Unorm);
    let probe = gpu.buffer(vec![0u32]);
    commands.spawn((
        PaintPattern { canvas: pattern.clone(), probe: probe.clone() },
        Dispatch::per_pixel(&pattern),
        RunOnce,
    ));
    commands.spawn(CpuMirror::new(&probe));

    let sphere = meshes.add(Sphere::new(0.8).mesh().uv(48, 24));
    let tints = [
        LinearRgba::rgb(1.0, 0.35, 0.2),
        LinearRgba::rgb(0.3, 0.8, 1.0),
        LinearRgba::rgb(1.0, 0.85, 0.4),
        LinearRgba::rgb(0.6, 1.0, 0.45),
        LinearRgba::rgb(0.85, 0.45, 1.0),
    ];
    for (i, tint) in tints.into_iter().enumerate() {
        let material = glazes.add(Glaze {
            tint,
            roughness: 0.35 + 0.1 * i as f32,
            stripes: 2.0 + i as f32,
            pattern: pattern.0.clone(),
            banded: i % 2 == 1,
        });
        let x = (i as f32 - 2.0) * 1.9;
        commands.spawn((
            Mesh3d(sphere.clone()),
            MeshMaterial3d(material),
            Transform::from_xyz(x, 0.8, 0.0),
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 8.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.33, 0.36),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    commands.spawn((
        Orbit,
        PointLight { intensity: 2.5e6, range: 30.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(4.0, 4.0, 0.0),
    ));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 3.2, 8.5).looking_at(Vec3::new(0.0, 0.6, 0.0), Vec3::Y),
    ));
}

/// The light makes one full orbit every 8 s.
fn orbit(time: Res<Time>, mut light: Single<&mut Transform, With<Orbit>>) {
    let a = time.elapsed_secs() * std::f32::consts::TAU / 8.0;
    light.translation = Vec3::new(5.0 * a.cos(), 3.5, 3.0 * a.sin());
}

/// Fixed horizontal field of view (~62°): the five spheres fit in any window aspect ratio.
fn keep_width(mut projection: Single<&mut Projection, With<Camera3d>>) {
    if let Projection::Perspective(p) = &mut **projection {
        let fov = 2.0 * ((62f32.to_radians() / 2.0).tan() / p.aspect_ratio).atan();
        if (p.fov - fov).abs() > 1e-4 {
            p.fov = fov;
        }
    }
}

/// PASS: the kernel painted the whole texture (probe = 256²) and the user module loaded.
fn report(
    mirror: Single<&CpuMirror<u32>>,
    assets: Res<AssetServer>,
    glazes: Res<Assets<Glaze>>,
    mut check: ResMut<ExampleCheck>,
) {
    let painted = mirror.latest().map_or(0, |p| p[0]);
    let module = assets.load::<Shader>("materials/surface_basic.wesl");
    let loaded = assets.is_loaded_with_dependencies(&module);
    let ok = painted == TEX * TEX && loaded && glazes.len() == 5;
    check.set(ok, format!("pixels painted = {painted}, user module loaded = {loaded}"));
}
