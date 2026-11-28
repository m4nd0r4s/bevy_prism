//! Demo toon (Fase 5): personagens e objetos `model = Toon` (luz própria do `bevy_prism::shading`)
//! sob uma direcional e uma pontual, as duas com sombra; um `Outline` (`PostProcessMaterial` que
//! lê depth e normais do prepass, `BeforeTonemap`) e uma vinheta escrita pelo usuário
//! (`AfterTonemap`). Espaço liga e desliga o pós.
//!
//! Verificação (`PRISM_EXIT_AFTER`): captura sem o pós (`PostWeight(0)`, o controle) e com ele.
//! Com o pós há bordas na silhueta de cada corpo e cabeça (pixels pretos num anel em volta da
//! silhueta projetada); sem ele, nenhuma. O tom dos objetos é em faixas: o histograma da
//! luminância dentro de cada esfera tem no máximo `bandas + 2` picos.
//!
//!   cargo run -p bevy_prism --example toon_scene
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example toon_scene   # sai e imprime PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, world_to_capture,
};
use bevy_prism::prelude::*;

/// Superfície dos personagens (`assets/materials/toon_scene.wesl`).
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/toon_scene.wesl", model = Toon)]
struct ToonPaint {
    #[param]
    tint: LinearRgba,
    #[param]
    accent: LinearRgba,
    /// Listras por metro (0 = cor lisa).
    #[param]
    stripes: f32,
    /// Degraus do difuso (`Surface.custom.x` do `Toon`).
    #[param]
    bands: f32,
}

/// Contorno por depth e normal (o mesmo `assets/post/outline.wesl` do `post_effects`).
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
struct Outline {
    #[param]
    color: LinearRgba,
    #[param(range = 0.5..=4.0)]
    thickness: f32,
    #[param]
    depth_threshold: f32,
    #[param]
    normal_threshold: f32,
}

/// Vinheta do usuário (`assets/post/vignette.wesl`), sobre a cor já tonemapeada.
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/vignette.wesl", stage = AfterTonemap)]
struct Vignette {
    #[param]
    color: LinearRgba,
    #[param(range = 0.0..=1.0)]
    intensity: f32,
    #[param]
    radius: f32,
    #[param]
    smoothness: f32,
}

const BANDS: f32 = 3.0;
const BODY: f32 = 0.65;
const HEAD: f32 = 0.4;
const CHARACTERS: [(f32, f32, LinearRgba); 3] = [
    (-2.8, 0.3, LinearRgba::rgb(0.8, 0.3, 0.2)),
    (0.0, -0.4, LinearRgba::rgb(0.25, 0.6, 0.3)),
    (2.8, 0.3, LinearRgba::rgb(0.3, 0.4, 0.85)),
];
/// Intensidade da pontual (lúmens).
const POINT_LM: f32 = 250_000.0;
/// Frames do roteiro: captura só com a direcional (sem o pós), liga a pontual, captura sem o pós
/// (o controle), liga o pós, captura com ele.
const SINGLE: u32 = 50;
const OFF: u32 = 90;
const ON: u32 = 140;

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — toon_scene".into(),
                    resolution: (1200, 640).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
        ))
        .add_surface_material::<ToonPaint>()
        .add_post_process_material::<Outline>()
        .add_post_process_material::<Vignette>()
        .add_systems(Startup, setup)
        .add_systems(Update, (bob, orbit_light, toggle, verify))
        .run()
}

fn scripted() -> bool {
    std::env::var_os("PRISM_EXIT_AFTER").is_some()
}

/// Uma esfera medida pelo roteiro: raio no mundo e se entra no histograma (os corpos: a cabeça
/// tem o nariz por cima).
#[derive(Component)]
struct Measured(f32, bool);

/// Personagem que balança (parado sob o roteiro).
#[derive(Component)]
struct Bob(f32);

#[derive(Component)]
struct Orbit;

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut toon: ResMut<Assets<ToonPaint>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let mut paint = |tint: LinearRgba, accent: LinearRgba, stripes: f32| {
        toon.add(ToonPaint { tint, accent, stripes, bands: BANDS })
    };
    let body = meshes.add(Sphere::new(BODY).mesh().uv(64, 32));
    let head = meshes.add(Sphere::new(HEAD).mesh().uv(48, 24));
    let hat = meshes.add(Cone { radius: 0.36, height: 0.55 });
    let nose = meshes.add(Cone { radius: 0.07, height: 0.3 });
    let cream = LinearRgba::rgb(0.9, 0.85, 0.75);
    for (i, &(x, z, tint)) in CHARACTERS.iter().enumerate() {
        let root = commands
            .spawn((Transform::from_xyz(x, 0.0, z), Visibility::default(), Bob(i as f32 * 2.1)))
            .id();
        commands.spawn((
            Mesh3d(body.clone()),
            MeshMaterial3d(paint(tint, tint, 0.0)),
            Transform::from_xyz(0.0, BODY, 0.0),
            Measured(BODY, true),
            ChildOf(root),
        ));
        commands.spawn((
            Mesh3d(head.clone()),
            MeshMaterial3d(paint(cream, cream, 0.0)),
            Transform::from_xyz(0.0, 2.0 * BODY + HEAD + 0.05, 0.0),
            Measured(HEAD, false),
            ChildOf(root),
        ));
        commands.spawn((
            Mesh3d(hat.clone()),
            MeshMaterial3d(paint(tint, LinearRgba::rgb(0.95, 0.9, 0.3), 9.0)),
            Transform::from_xyz(0.0, 2.0 * BODY + 2.0 * HEAD + 0.27, 0.0),
            ChildOf(root),
        ));
        commands.spawn((
            Mesh3d(nose.clone()),
            MeshMaterial3d(paint(LinearRgba::rgb(0.95, 0.45, 0.1), cream, 0.0)),
            Transform::from_xyz(0.0, 2.0 * BODY + HEAD + 0.05, HEAD + 0.1)
                .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
            ChildOf(root),
        ));
    }
    // Objetos de cena, também Toon.
    commands.spawn((
        Mesh3d(meshes.add(Torus::new(0.25, 0.55))),
        MeshMaterial3d(paint(LinearRgba::rgb(0.85, 0.6, 0.15), cream, 0.0)),
        Transform::from_xyz(-1.4, 0.25, 2.0),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(0.8, 0.8, 0.8))),
        MeshMaterial3d(paint(LinearRgba::rgb(0.6, 0.3, 0.7), cream, 0.0)),
        Transform::from_xyz(1.5, 0.4, 2.0).with_rotation(Quat::from_rotation_y(0.6)),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(20.0, 12.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.7, 0.75, 0.6),
            perceptual_roughness: 0.95,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 6000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(-4.0, 7.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        PointLight {
            color: Color::srgb(1.0, 0.75, 0.45),
            // Sob o roteiro, começa apagada (a primeira captura é só com a direcional).
            intensity: if scripted() { 0.0 } else { POINT_LM },
            range: 12.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(4.5, 3.0, 2.5),
        Orbit,
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(0.55, 0.68, 0.82)),
            ..default()
        },
        Projection::Perspective(PerspectiveProjection { fov: 0.62, ..default() }),
        Transform::from_xyz(0.0, 3.6, 10.0).looking_at(Vec3::new(0.0, 1.1, 0.0), Vec3::Y),
        // O outline lê depth e normais do prepass; com MSAA o efeito seria pulado (aviso).
        (DepthPrepass, NormalPrepass, Msaa::Off),
        Outline {
            color: LinearRgba::BLACK,
            thickness: 1.5,
            depth_threshold: 0.04,
            normal_threshold: 0.6,
        },
        Vignette {
            // Preto: o contorno continua preto sob a vinheta (o roteiro conta pixels pretos).
            color: LinearRgba::BLACK,
            intensity: 0.8,
            radius: 1.0,
            smoothness: 1.5,
        },
        // Sob o roteiro, começa sem o pós (a captura "sem" é o controle).
        PostWeight(if scripted() { 0.0 } else { 1.0 }),
    ));
}

/// Os personagens balançam e a pontual dá a volta na cena (tudo parado sob o roteiro).
fn bob(time: Res<Time>, mut q: Query<(&mut Transform, &Bob)>) {
    if scripted() {
        return;
    }
    for (mut t, b) in &mut q {
        let s = time.elapsed_secs() * 2.0 + b.0;
        t.translation.y = 0.12 * s.sin().abs();
        t.rotation = Quat::from_rotation_y(0.3 * (s * 0.5).sin());
    }
}

fn orbit_light(time: Res<Time>, mut light: Single<&mut Transform, With<Orbit>>) {
    if scripted() {
        return;
    }
    let a = time.elapsed_secs() * 0.4;
    light.translation = Vec3::new(4.5 * a.cos(), 3.0, 2.5 + 2.0 * a.sin());
}

/// Espaço liga e desliga o pós (fora do roteiro).
fn toggle(keys: Res<ButtonInput<KeyCode>>, mut weight: Single<&mut PostWeight>) {
    if keys.just_pressed(KeyCode::Space) {
        weight.0 = if weight.0 > 0.0 { 0.0 } else { 1.0 };
    }
}

/// Uma esfera na captura: centro e raio em pixels.
struct Disk {
    center: Vec2,
    radius: f32,
}

/// Pixels quase pretos num anel em volta da silhueta (`[0,85 r, 1,2 r]`).
fn edge_pixels(img: &Image, d: &Disk) -> u32 {
    let mut n = 0;
    let r = d.radius * 1.2;
    for y in (d.center.y - r) as i32..=(d.center.y + r) as i32 {
        for x in (d.center.x - r) as i32..=(d.center.x + r) as i32 {
            let dist = Vec2::new(x as f32, y as f32).distance(d.center);
            if dist < d.radius * 0.85 || dist > r || x < 0 || y < 0 {
                continue;
            }
            if let Ok(c) = img.get_color_at(x as u32, y as u32) {
                let s = c.to_srgba();
                if s.red.max(s.green).max(s.blue) < 0.06 {
                    n += 1;
                }
            }
        }
    }
    n
}

/// Picos do histograma da luminância (sRGB, 48 classes) dentro de `0,8 r`, sem os pretos do
/// contorno: classes com ≥ 2 % dos pixels e maiores que as vizinhas.
fn luminance_peaks(img: &Image, d: &Disk) -> usize {
    const BINS: usize = 48;
    let mut hist = [0u32; BINS];
    let mut total = 0u32;
    let r = d.radius * 0.8;
    for y in (d.center.y - r) as i32..=(d.center.y + r) as i32 {
        for x in (d.center.x - r) as i32..=(d.center.x + r) as i32 {
            if x < 0 || y < 0 || Vec2::new(x as f32, y as f32).distance(d.center) > r {
                continue;
            }
            let Ok(c) = img.get_color_at(x as u32, y as u32) else { continue };
            let s = c.to_srgba();
            let l = 0.2126 * s.red + 0.7152 * s.green + 0.0722 * s.blue;
            if l < 0.06 {
                continue;
            }
            hist[((l * BINS as f32) as usize).min(BINS - 1)] += 1;
            total += 1;
        }
    }
    let min = (total as f32 * 0.02).max(1.0) as u32;
    (0..BINS)
        .filter(|&i| {
            let left = if i > 0 { hist[i - 1] } else { 0 };
            let right = if i + 1 < BINS { hist[i + 1] } else { 0 };
            hist[i] >= min && hist[i] > left && hist[i] >= right
        })
        .count()
}

/// PASS: com o pós, cada corpo e cabeça tem contorno (pixels pretos no anel da silhueta acima de
/// metade do perímetro); sem ele, nenhum; e cada corpo toon tem de 2 a `bandas + 2` picos de
/// luminância sob uma luz (na captura sem o pós, para o contorno e a vinheta não contarem). Os
/// picos com as duas luzes são só informados: o `Toon` quantiza por luz (decisão P3 da Fase 5,
/// sem `resolve()` no `light@1`), e a soma de duas luzes em faixas tem mais degraus.
#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mut weight: Single<&mut PostWeight>,
    mut point: Single<&mut PointLight>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    spheres: Query<(&Measured, &GlobalTransform)>,
    mut frame: Local<u32>,
    mut done: Local<Option<(bool, String)>>,
) {
    if !scripted() {
        return;
    }
    *frame += 1;
    match *frame {
        SINGLE => caps.request(&mut commands, "single"),
        f if f == SINGLE + 5 => point.intensity = POINT_LM,
        OFF => caps.request(&mut commands, "off"),
        f if f == OFF + 10 => weight.0 = 1.0,
        ON => caps.request(&mut commands, "on"),
        _ => {}
    }
    if let Some((ok, detail)) = &*done {
        check.set(*ok, detail.clone());
        return;
    }
    let (Some(single), Some(off), Some(on)) = (caps.get("single"), caps.get("off"), caps.get("on"))
    else {
        check.set(false, "esperando as capturas");
        return;
    };
    let cam = (camera.0, camera.1);
    let right = camera.1.right();
    let disks: Vec<(Disk, bool)> = spheres
        .iter()
        .filter_map(|(m, gt)| {
            let c = gt.translation();
            let p = world_to_capture(cam, &window, on, c)?;
            let q = world_to_capture(cam, &window, on, c + right * m.0)?;
            Some((Disk { center: p, radius: p.distance(q) }, m.1))
        })
        .collect();
    let mut min_edge_ratio = f32::MAX;
    let mut control_edges = 0;
    let (mut peaks_one, mut peaks_two) = (Vec::new(), Vec::new());
    for (d, histogram) in &disks {
        let perimeter = std::f32::consts::TAU * d.radius;
        min_edge_ratio = min_edge_ratio.min(edge_pixels(on, d) as f32 / perimeter);
        control_edges += edge_pixels(off, d);
        if *histogram {
            peaks_one.push(luminance_peaks(single, d));
            peaks_two.push(luminance_peaks(off, d));
        }
    }
    let max_peaks = BANDS as usize + 2;
    let ok = disks.len() == 6
        && min_edge_ratio > 0.5
        && control_edges == 0
        && peaks_one.len() == 3
        && peaks_one.iter().all(|&p| (2..=max_peaks).contains(&p));
    let detail = format!(
        "{} esferas toon; contorno: menor razão pixels pretos/perímetro {min_edge_ratio:.2} com o \
         pós, {control_edges} pixels pretos sem ele; picos de luminância por corpo: \
         {peaks_one:?} só com a direcional (bandas {BANDS}, máx. {max_peaks}), {peaks_two:?} \
         com a direcional e a pontual (informativo: faixas por luz, P3)",
        disks.len()
    );
    check.set(ok, detail.clone());
    *done = Some((ok, detail));
}
