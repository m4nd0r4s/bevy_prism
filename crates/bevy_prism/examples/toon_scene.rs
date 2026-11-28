//! Toon demo (Phase 5): `model = Toon` characters and props (custom lighting from
//! `bevy_prism::shading`) under a directional and a point light, both with shadows; an `Outline`
//! (`PostProcessMaterial` that reads the prepass depth and normals, `BeforeTonemap`) and a
//! user-written vignette (`AfterTonemap`). Space toggles post-processing.
//!
//! Check (`PRISM_EXIT_AFTER`): capture without post-processing (`PostWeight(0)`, the control) and
//! with it. With post-processing there are edges on the silhouette of each body and head (black
//! pixels in a ring around the projected silhouette); without it, none. The objects' shading is
//! banded: the luminance histogram inside each sphere has at most `bands + 2` peaks.
//!
//!   cargo run -p bevy_prism --example toon_scene
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example toon_scene   # exits and prints PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, world_to_capture,
};
use bevy_prism::prelude::*;

/// Surface of the characters (`assets/materials/toon_scene.wesl`).
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/toon_scene.wesl", model = Toon)]
struct ToonPaint {
    #[param]
    tint: LinearRgba,
    #[param]
    accent: LinearRgba,
    /// Stripes per meter (0 = solid color).
    #[param]
    stripes: f32,
    /// Diffuse steps (`Surface.custom.x` of `Toon`).
    #[param]
    bands: f32,
}

/// Outline from depth and normal (the same `assets/post/outline.wesl` as `post_effects`).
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

/// User vignette (`assets/post/vignette.wesl`), over the already tonemapped color.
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
/// Point light intensity (lumens).
const POINT_LM: f32 = 250_000.0;
/// Script frames: capture with only the directional light (no post-processing), turn on the point
/// light, capture without post-processing (the control), turn post-processing on, capture with it.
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

/// A sphere measured by the script: world radius and whether it goes into the histogram (the
/// bodies: the head has the nose on top of it).
#[derive(Component)]
struct Measured(f32, bool);

/// A character that bobs (still under the script).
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
    // Scene props, also Toon.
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
            // Under the script, starts off (the first capture uses only the directional light).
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
        // The outline reads the prepass depth and normals; with MSAA the effect would be skipped
        // (warning).
        (DepthPrepass, NormalPrepass, Msaa::Off),
        Outline {
            color: LinearRgba::BLACK,
            thickness: 1.5,
            depth_threshold: 0.04,
            normal_threshold: 0.6,
        },
        Vignette {
            // Black: the outline stays black under the vignette (the script counts black pixels).
            color: LinearRgba::BLACK,
            intensity: 0.8,
            radius: 1.0,
            smoothness: 1.5,
        },
        // Under the script, starts without post-processing (the "off" capture is the control).
        PostWeight(if scripted() { 0.0 } else { 1.0 }),
    ));
}

/// The characters bob and the point light circles the scene (everything still under the script).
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

/// Space toggles post-processing (outside the script).
fn toggle(keys: Res<ButtonInput<KeyCode>>, mut weight: Single<&mut PostWeight>) {
    if keys.just_pressed(KeyCode::Space) {
        weight.0 = if weight.0 > 0.0 { 0.0 } else { 1.0 };
    }
}

/// A sphere in the capture: center and radius in pixels.
struct Disk {
    center: Vec2,
    radius: f32,
}

/// Near-black pixels in a ring around the silhouette (`[0.85 r, 1.2 r]`).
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

/// Peaks of the luminance histogram (sRGB, 48 bins) within `0.8 r`, excluding the outline's
/// blacks: bins with ≥ 2 % of the pixels and larger than their neighbors.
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

/// PASS: with post-processing, each body and head has an outline (black pixels in the silhouette
/// ring above half the perimeter); without it, none; and each toon body has 2 to `bands + 2`
/// luminance peaks under one light (in the capture without post-processing, so the outline and
/// vignette don't count). The peaks with both lights are only reported: `Toon` quantizes per light
/// (Phase 5 decision P3, no `resolve()` in `light@1`), and the sum of two banded lights has more
/// steps.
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
        check.set(false, "waiting for the captures");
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
        "{} toon spheres; outline: smallest black pixels/perimeter ratio {min_edge_ratio:.2} with \
         post-processing, {control_edges} black pixels without it; luminance peaks per body: \
         {peaks_one:?} with only the directional light (bands {BANDS}, max {max_peaks}), {peaks_two:?} \
         with the directional and point lights (informational: bands per light, P3)",
        disks.len()
    );
    check.set(ok, detail.clone());
    *done = Some((ok, detail));
}
