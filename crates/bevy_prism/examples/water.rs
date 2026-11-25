//! Água simples (prism-aov.19): um surface material `Water` com ondas no `vertex()` (três ondas
//! direcionais com normal analítica), transmissão especular (`features(transmission)`: o fundo e
//! os objetos submersos aparecem refratados) e **depth fade**: a cor e a transmissão dependem
//! de quanta água há entre a superfície e o fundo, lida da depth do prepass com o módulo mínimo
//! `bevy_prism::scene` (`scene_depth_linear` − `fragment_depth_linear`). Onde a água é rasa
//! (beira, em volta dos objetos) aparece espuma.
//!
//! Requisitos na câmera: `ScreenSpaceTransmission` (a refração da cena; sem ele o Bevy só refrata
//! o environment map), `DepthPrepass` e `Msaa::Off` (depth fade); no material, `prepass = false`
//! (a depth lida tem de ser a do fundo, não a da própria água).
//!
//! Verificação (`PRISM_EXIT_AFTER`, câmera parada): a água se move (duas capturas diferem na
//! água e não no céu), a água rasa da beira é mais clara/verde que a funda, e a parte submersa
//! da boia vermelha aparece vermelha através da água (transmissão).
//!
//!   cargo run --release -p bevy_prism --example water
//!   PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example water   # sai e imprime PASS
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::VertexAttributeValues;
use bevy::pbr::ScreenSpaceTransmission;
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
    world_to_capture,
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
    /// Amplitude das ondas (m).
    #[param]
    wave_amp: f32,
    /// Profundidade (m) em que a água fica "funda".
    #[param]
    fade_distance: f32,
}

const SKY: Color = Color::srgb(0.6, 0.74, 0.9);
/// Boia vermelha, metade submersa (centro na linha d'água).
const BUOY: Vec3 = Vec3::new(-2.6, 0.0, 5.2);
const BUOY_R: f32 = 0.9;

fn main() -> AppExit {
    let mut app = App::new();
    // Sob a verificação, o tempo avança 1/120 s por frame: a fase das ondas nas capturas não
    // depende da taxa de quadros da tela (120 Hz desbloqueada, 60 Hz bloqueada).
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
                resizable: false,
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
    .run()
}

/// Fundo do lago: uma bacia que sobe acima da água a ~13 m do centro.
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
    // Fundo e margens.
    let mut ground = Plane3d::default().mesh().size(90.0, 90.0).subdivisions(180).build();
    if let Some(VertexAttributeValues::Float32x3(pos)) =
        ground.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in pos.iter_mut() {
            p[1] = ground_height(p[0], p[2]);
        }
    }
    // Cor por altura (cor de vértice): fundo, areia da margem e grama acima.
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

    // Objetos parcialmente submersos.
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
    // Um píer de madeira saindo da margem.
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

    // A água: um plano subdividido (as ondas são deslocamento de vértice).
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
        // Sem isto a transmissão só refrata o environment map (nenhum aqui): a água sairia preta.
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
    check.set(false, format!("verificação em andamento (módulo carregado = {loaded})"));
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
    // Água funda no centro, rasa perto da margem da frente, e a parte submersa da boia (vista
    // através da água, logo abaixo da linha d'água, do lado da câmera).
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
            "ondas: a água mudou {moved:.3} entre capturas (céu {sky_moved:.4}); depth fade: \
             verde raso {:.3} vs fundo {:.3}; boia submersa (transmissão): rgb ({:.2}, {:.2}, {:.2})",
            cs.green, cd.green, cu.red, cu.green, cu.blue
        ),
    ));
}
