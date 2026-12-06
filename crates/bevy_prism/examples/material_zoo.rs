//! **Material zoo** (prism-cdw.11): five pedestals, five materials, every one a `.pgraph` shader graph
//! (`assets/materials/material_zoo/*.pgraph`), under a camera that dollies slowly along the gallery.
//!
//! | Pedestal | Graph | What the nodes do |
//! |---|---|---|
//! | Hologram | `hologram.pgraph` | `Fresnel` rim, scanlines that scroll, a soft band that sweeps up, a flicker from `Time` and a hash, and a **vertex chain** that slips bands of the figure sideways; additive and unlit |
//! | Force field | `force_field.pgraph` | **scene depth** (`Scene Depth` minus `Fragment Depth`) glows where the shield cuts through anything, Voronoi (`Worley`) cells over the sphere that shimmer, a pulse that climbs it; a dark cube drifts through it |
//! | Glass | `glass.pgraph` | **scene color** (`Scene Color`) read at three screen offsets made from the **view-space normal** (dispersion), a thickness tint, a sky reflection and the sun's glint, in front of a wall of light bars |
//! | Ice | `ice.pgraph` | two scales of Worley cracks, frost from `fbm`, a deep blue glow inside, `features: [subsurface]` |
//! | Lava | `lava.pgraph` | a curl-noise current carries the point, `fbm` read at the carried point is the crust, whose threshold breathes; HDR emissive that blooms, a crust that glows where it is thin |
//!
//! Each graph is also **converted to code**: `zoo_<name>.wesl` next to the graphs in
//! `assets/materials/material_zoo/` is what the editor's *Convert to code* wrote (it writes a Rust snippet too,
//! which is not committed) (run
//! `PRISM_GRAPH_TOUR_CONVERT=1` on `graph_editor`, see `docs/guide/recording.md`), and the screenshots of the
//! graphs in the editor are `docs/img/v0.7.1/material_zoo-<name>-graph.png`.
//!
//! The check (`PRISM_EXIT_AFTER=500`, fixed 1/60 s step), by captures of the whole gallery:
//!
//! * **each material renders**: against a capture of the empty gallery, the exhibit's region (a disc
//!   around it) changes on more than a fifth of its pixels and is not flat (its luma varies);
//! * **the force field brightens at the intersections**: with the cube drifted into the shield, what the
//!   depth glow adds (the capture minus the same one with the shield's `edge_width` at almost zero, so only
//!   the `Scene Depth` term differs) in the disc where they meet is positive, and it is nothing with the cube
//!   away or in a control disc on the other side of the shield;
//! * **the glass shows the background through it, distorted**: against the same frame without the glass,
//!   its disc still has the wall's bars (it varies, its mean is within a factor of the background's) but differs
//!   from the plain background pixel by pixel;
//! * timing: how long the check took.
//!
//! Under `PRISM_RECORD` (`scripts/record.sh material_zoo`) the loop is 12 s: the camera dollies to the end of
//! the gallery and back.
//!
//!   cargo run --release -p bevy_prism --example material_zoo
//!   PRISM_EXIT_AFTER=500 cargo run -p bevy_prism --example material_zoo   # exits and prints PASS
//!   scripts/record.sh material_zoo
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use bevy::asset::RenderAssetUsages;
use bevy::camera::Hdr;
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::pbr::ScreenSpaceTransmission;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordClock,
    RecordPreset, fixed_step_under_check, world_to_capture,
};
use bevy_prism::prelude::*;

#[path = "support/graph_probe.rs"]
mod graph_probe;
use graph_probe::luma;
#[path = "support/shapes.rs"]
mod shapes;

const LOOP: f32 = 12.0;
const FRAME: f32 = 1.0 / 60.0;
/// Distance between pedestals (m).
const SPACING: f32 = 3.7;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Hologram,
    Field,
    Glass,
    Ice,
    Lava,
}

const KINDS: [Kind; 5] = [Kind::Hologram, Kind::Field, Kind::Glass, Kind::Ice, Kind::Lava];

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Hologram => "hologram",
            Kind::Field => "force_field",
            Kind::Glass => "glass",
            Kind::Ice => "ice",
            Kind::Lava => "lava",
        }
    }

    fn x(self) -> f32 {
        (KINDS.iter().position(|k| *k == self).unwrap() as f32 - 2.0) * SPACING
    }

    /// Where the exhibit's center is.
    fn center(self) -> Vec3 {
        Vec3::new(self.x(), 1.0 + self.radius() * 1.05, 0.0)
    }

    /// The exhibit's radius (m): the disc the check looks at.
    fn radius(self) -> f32 {
        match self {
            Kind::Hologram => 0.78,
            Kind::Field => 1.25,
            Kind::Glass => 0.82,
            Kind::Ice => 0.88,
            Kind::Lava => 0.86,
        }
    }
}

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Free,
    Record,
    Check,
}

/// An exhibit (hidden in some captures of the check).
#[derive(Component)]
struct Exhibit(Kind);

/// The dark cube that drifts through the force field.
#[derive(Component)]
struct Probe;

#[derive(Component)]
struct LavaGlow;

/// The hologram turns twice a loop.
#[derive(Component)]
struct Spin;

/// What the check holds: where the probe is (`None`: its drift) and whether the exhibits show.
#[derive(Resource, Default)]
struct Hold {
    probe: Option<Vec3>,
    hide_all: bool,
    hide_glass: bool,
    /// The shield's `edge_width` for the check (a tiny one turns the depth glow off).
    edge: Option<f32>,
    camera: bool,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_ZOO_FREE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — material_zoo".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        DynamicSurfaceMaterialPlugin,
        PrismExamplePlugin,
    ))
    .insert_resource(mode)
    .insert_resource(Hold::default())
    .insert_resource(ClearColor(Color::srgb(0.01, 0.012, 0.02)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.5, 0.6, 1.0),
        brightness: 45.0,
        ..default()
    })
    .insert_resource(record_preset())
    .add_systems(Startup, setup)
    .add_systems(Update, (hold, drift, spin, dolly, flicker, verify).chain());
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The loop
// ---------------------------------------------------------------------------------------------

/// The camera at time `t` of a loop of `period`: a slow dolly along the gallery and back, looking a
/// little ahead of itself. Periodic.
fn camera_pose(t: f32, period: f32) -> Transform {
    let a = TAU * t / period.max(1e-3);
    let x = -7.2 * a.cos();
    let eye = Vec3::new(x, 1.75 + 0.12 * (2.0 * a).sin(), 7.6);
    let look = Vec3::new(x + 0.6 * a.sin(), 1.95, 0.0);
    Transform::from_translation(eye).looking_at(look, Vec3::Y)
}

/// The check's camera: all five pedestals in view.
fn check_pose() -> Transform {
    Transform::from_xyz(0.0, 2.6, 14.5).looking_at(Vec3::new(0.0, 1.6, 0.0), Vec3::Y)
}

fn record_preset() -> RecordPreset {
    RecordPreset::new(LOOP)
        .warmup(3.0)
        .xfade(0.0)
        .poster(0.74)
        .camera(|t, period, tf, _| *tf = camera_pose(t, period))
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

/// A wall of vertical light bars, as a texture: dark with thin emissive bars of four hues.
fn bars_texture() -> Image {
    let (w, h) = (2048u32, 8u32);
    let hues: [[f32; 3]; 4] =
        [[0.1, 0.8, 1.0], [1.0, 0.2, 0.6], [1.0, 0.65, 0.12], [0.55, 0.3, 1.0]];
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for _y in 0..h {
        for x in 0..w {
            // 30 m over 2048 px; a bar every 0.95 m, 0.16 m wide.
            // (shifted so that a bar stands right behind the glass, at x = 0)
            let m = x as f32 / w as f32 * 30.0 + 0.285;
            let k = (m / 0.95).floor();
            let f = m / 0.95 - k;
            let v = if f < 0.17 { 1.0 } else { 0.07 };
            let c = hues[(k as usize) % 4];
            let to8 = |c: f32| (c.powf(1.0 / 2.2) * 255.0 * v).round() as u8;
            data.extend_from_slice(&[to8(c[0]), to8(c[1]), to8(c[2]), 255]);
        }
    }
    Image::new(
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let graph = |n: &str| -> Handle<DynamicSurfaceMaterial> {
        server.load(format!("materials/material_zoo/{n}.pgraph"))
    };
    let concrete = standard.add(StandardMaterial {
        base_color: Color::srgb(0.2, 0.21, 0.24),
        perceptual_roughness: 0.55,
        ..default()
    });
    // The floor: dark and glossy.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 40.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.035, 0.04, 0.05),
            perceptual_roughness: 0.28,
            reflectance: 0.6,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.0, 6.0),
    ));
    // The wall of light bars behind the gallery.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::new(Vec3::Z, Vec2::new(15.0, 4.5)).mesh())),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: LinearRgba::rgb(2.6, 2.6, 2.6),
            emissive_texture: Some(images.add(bars_texture())),
            perceptual_roughness: 1.0,
            ..default()
        })),
        Transform::from_xyz(0.0, 4.5, -4.2),
        NotShadowCaster,
        NotShadowReceiver,
    ));
    // The pedestals, each with a spot above it.
    let pedestal = meshes.add(Cylinder::new(0.8, 1.0).mesh().resolution(64));
    let cap = meshes.add(Cylinder::new(0.9, 0.08).mesh().resolution(64));
    let tints = [
        Color::srgb(0.7, 0.85, 1.0),
        Color::srgb(0.8, 0.9, 1.0),
        Color::srgb(1.0, 0.98, 0.95),
        Color::srgb(0.75, 0.88, 1.0),
        Color::srgb(1.0, 0.7, 0.45),
    ];
    for (k, tint) in KINDS.iter().zip(tints) {
        let x = k.x();
        commands.spawn((
            Mesh3d(pedestal.clone()),
            MeshMaterial3d(concrete.clone()),
            Transform::from_xyz(x, 0.5, 0.0),
        ));
        commands.spawn((
            Mesh3d(cap.clone()),
            MeshMaterial3d(concrete.clone()),
            Transform::from_xyz(x, 1.02, 0.0),
        ));
        commands.spawn((
            SpotLight {
                intensity: 900_000.0,
                range: 14.0,
                color: tint,
                shadow_maps_enabled: true,
                outer_angle: 0.62,
                inner_angle: 0.35,
                ..default()
            },
            Transform::from_xyz(x + 0.4, 6.0, 2.2).looking_at(Vec3::new(x, 1.3, 0.0), Vec3::Y),
        ));
    }
    // 1. Hologram: a torus knot, with a faint projector ring on the cap.
    let holo = Kind::Hologram.center();
    commands.spawn((
        Exhibit(Kind::Hologram),
        Spin,
        Mesh3d(meshes.add(shapes::torus_knot(2.0, 3.0, 0.62, 0.075, 320, 14))),
        DynamicMaterial3d(graph("hologram")),
        Transform::from_translation(holo + Vec3::Y * 0.3)
            .with_rotation(Quat::from_rotation_x(0.35)),
        NotShadowCaster,
        NotShadowReceiver,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Annulus::new(0.52, 0.62).mesh().resolution(96))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: LinearRgba::rgb(0.2, 1.6, 2.4),
            unlit: true,
            ..default()
        })),
        Transform::from_xyz(Kind::Hologram.x(), 1.07, 0.0)
            .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        NotShadowCaster,
    ));
    // 2. Force field: a core on the cap, the shield around it, and a cube that drifts through it.
    let ff = Kind::Field.center();
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.26).mesh().uv(48, 24))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: LinearRgba::rgb(1.2, 3.0, 6.0),
            ..default()
        })),
        Transform::from_translation(ff),
        NotShadowCaster,
    ));
    commands.spawn((
        Exhibit(Kind::Field),
        Mesh3d(meshes.add(Sphere::new(Kind::Field.radius()).mesh().uv(96, 48))),
        DynamicMaterial3d(graph("force_field")),
        Transform::from_translation(ff),
        NotShadowCaster,
        NotShadowReceiver,
    ));
    commands.spawn((
        Probe,
        Mesh3d(meshes.add(Cuboid::new(0.8, 0.8, 0.8))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.1, 0.1, 0.12),
            metallic: 0.8,
            perceptual_roughness: 0.3,
            ..default()
        })),
        Transform::from_translation(ff),
    ));
    // 3. Glass: a sphere on its cap.
    commands.spawn((
        Exhibit(Kind::Glass),
        Mesh3d(meshes.add(Sphere::new(Kind::Glass.radius()).mesh().uv(128, 64))),
        DynamicMaterial3d(graph("glass")),
        Transform::from_translation(Kind::Glass.center()),
        NotShadowCaster,
    ));
    // 4. Ice: a faceted crystal.
    commands.spawn((
        Exhibit(Kind::Ice),
        Mesh3d(meshes.add(shapes::crystal(Kind::Ice.radius(), 2.3))),
        DynamicMaterial3d(graph("ice")),
        Transform::from_translation(Kind::Ice.center()).with_rotation(Quat::from_rotation_y(0.6)),
    ));
    // 5. Lava: a boulder, with an orange light that breathes (see `flicker`).
    commands.spawn((
        Exhibit(Kind::Lava),
        Mesh3d(meshes.add(shapes::boulder(Kind::Lava.radius(), 5.1))),
        DynamicMaterial3d(graph("lava")),
        Transform::from_translation(Kind::Lava.center()),
    ));
    commands.spawn((
        LavaGlow,
        PointLight {
            intensity: 120_000.0,
            range: 6.0,
            color: Color::srgb(1.0, 0.45, 0.12),
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_translation(Kind::Lava.center() + Vec3::new(0.0, 0.1, 1.3)),
    ));
    // The camera: HDR, bloom for the emissives, depth prepass for the shield.
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 42f32.to_radians(), ..default() }),
        camera_pose(0.0, LOOP),
        Msaa::Off,
        DepthPrepass,
        ScreenSpaceTransmission::default(),
        Hdr,
        Bloom { intensity: 0.28, ..Bloom::NATURAL },
    ));
}

// ---------------------------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------------------------

fn scene_t(mode: Mode, time: &Time, rec: &RecordClock) -> f32 {
    match mode {
        Mode::Record => rec.t.unwrap_or(0.0),
        _ => time.elapsed_secs(),
    }
}

/// The check's holds: which exhibits show, where the probe is, the camera.
fn hold(
    h: Res<Hold>,
    mut materials: ResMut<Assets<DynamicSurfaceMaterial>>,
    mut ex: Query<(&Exhibit, &DynamicMaterial3d, &mut Visibility)>,
    mut cam: Single<&mut Transform, With<ExampleCaptureCamera>>,
) {
    for (e, m, mut v) in &mut ex {
        let hidden = h.hide_all || (h.hide_glass && e.0 == Kind::Glass);
        *v = if hidden { Visibility::Hidden } else { Visibility::Inherited };
        // The check compares captures taken a few frames apart: the shield's pulse must not move.
        if e.0 == Kind::Field
            && h.camera
            && let Some(mut mat) = materials.get_mut(&m.0)
        {
            let _ = mat.set("pulse_speed", 0.0f32);
            let _ = mat.set("edge_width", h.edge.unwrap_or(0.45));
        }
    }
    if h.camera {
        **cam = check_pose();
    }
}

/// The cube drifts in and out of the shield: across it from left to right and back, bobbing.
fn drift(
    mode: Res<Mode>,
    time: Res<Time>,
    rec: Res<RecordClock>,
    h: Res<Hold>,
    mut probe: Single<&mut Transform, With<Probe>>,
) {
    let c = Kind::Field.center();
    if let Some(p) = h.probe {
        probe.translation = p;
        return;
    }
    let t = scene_t(*mode, &time, &rec);
    let a = TAU * t / LOOP * 2.0;
    probe.translation =
        c + Vec3::new(1.55 * a.sin(), 0.28 * (a * 1.5).sin() - 0.1, 0.55 * a.cos() + 0.7);
    probe.rotation = Quat::from_euler(EulerRot::XYZ, a * 0.6, a * 0.9, 0.2);
}

fn spin(
    mode: Res<Mode>,
    time: Res<Time>,
    rec: Res<RecordClock>,
    h: Res<Hold>,
    mut q: Query<&mut Transform, With<Spin>>,
) {
    let t = if h.camera { 0.0 } else { scene_t(*mode, &time, &rec) };
    for mut tf in &mut q {
        tf.rotation = Quat::from_rotation_y(TAU * t / LOOP * 2.0) * Quat::from_rotation_x(0.35);
    }
}

/// Free mode: the camera dollies on the scene clock (a recording's preset drives it itself).
fn dolly(
    mode: Res<Mode>,
    time: Res<Time>,
    h: Res<Hold>,
    mut cam: Single<&mut Transform, With<ExampleCaptureCamera>>,
) {
    if *mode == Mode::Free && !h.camera {
        **cam = camera_pose(time.elapsed_secs(), LOOP);
    }
}

fn flicker(
    mode: Res<Mode>,
    time: Res<Time>,
    rec: Res<RecordClock>,
    mut glow: Single<&mut PointLight, With<LavaGlow>>,
) {
    let t = scene_t(*mode, &time, &rec);
    glow.intensity = 120_000.0 * (1.0 + 0.18 * (t * 3.1).sin() + 0.08 * (t * 7.3).sin());
}

// ---------------------------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------------------------

const WARMUP: u32 = 300;
const SETTLE: u32 = 6;

/// One capture and what the scene holds for it.
struct Shot {
    name: &'static str,
    hide_all: bool,
    hide_glass: bool,
    edge: Option<f32>,
    /// The probe's offset from the shield's center.
    probe: Vec3,
}

/// Far away, outside the shield.
const FAR: Vec3 = Vec3::new(4.0, 0.0, 0.0);
/// A cut that the camera sees: the cube just inside the shield's front, poking through it (away from the core).
const CUT: Vec3 = Vec3::new(0.63, 0.36, 0.67);
/// Where the shield's surface is cut (the point the check looks at) and the mirror point (a control).
const CUT_AT: Vec3 = Vec3::new(0.79, 0.445, 0.84);
const CONTROL_AT: Vec3 = Vec3::new(-0.79, 0.445, 0.84);

const SHOTS: [Shot; 7] = [
    Shot { name: "empty", hide_all: true, hide_glass: false, edge: None, probe: FAR },
    Shot { name: "full", hide_all: false, hide_glass: false, edge: None, probe: FAR },
    Shot { name: "no_glass", hide_all: false, hide_glass: true, edge: None, probe: FAR },
    Shot { name: "cut", hide_all: false, hide_glass: false, edge: None, probe: CUT },
    Shot { name: "cut_sharp", hide_all: false, hide_glass: false, edge: Some(0.0005), probe: CUT },
    Shot { name: "far_sharp", hide_all: false, hide_glass: false, edge: Some(0.0005), probe: FAR },
    Shot { name: "full_again", hide_all: false, hide_glass: false, edge: None, probe: FAR },
];

#[derive(Default)]
struct Verify {
    frame: u32,
    shot: usize,
    since: u32,
    requested: bool,
    started: Option<Instant>,
    result: Option<(bool, String)>,
}

/// The pixel of a world point in capture `img`.
fn px(cam: (&Camera, &GlobalTransform), window: &Window, img: &Image, p: Vec3) -> Vec2 {
    world_to_capture(cam, window, img, p).unwrap_or(Vec2::NAN)
}

/// The pixel radius of a world radius at a world point.
fn px_radius(
    cam: (&Camera, &GlobalTransform),
    window: &Window,
    img: &Image,
    p: Vec3,
    r: f32,
) -> f32 {
    (px(cam, window, img, p + Vec3::X * r).x - px(cam, window, img, p).x).abs().max(4.0)
}

/// `(mean luma, standard deviation of the luma, pixels)` of a disc.
fn disc_stats(img: &Image, c: Vec2, r: f32) -> (f32, f32, u32) {
    let (mut s, mut s2, mut n) = (0.0f64, 0.0f64, 0u32);
    let ri = r as i32;
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            if (dx * dx + dy * dy) as f32 > r * r {
                continue;
            }
            let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
            if x < 0 || y < 0 {
                continue;
            }
            if let Ok(col) = img.get_color_at(x as u32, y as u32) {
                let l = f64::from(luma(col.to_linear()));
                s += l;
                s2 += l * l;
                n += 1;
            }
        }
    }
    let m = s / f64::from(n.max(1));
    (m as f32, (s2 / f64::from(n.max(1)) - m * m).max(0.0).sqrt() as f32, n)
}

/// The fraction of the pixels of a disc whose luma differs by more than `thr` between two captures,
/// and the mean absolute difference.
fn disc_diff(a: &Image, b: &Image, c: Vec2, r: f32, thr: f32) -> (f32, f32) {
    let (mut bad, mut n, mut sum) = (0u32, 0u32, 0.0f64);
    let ri = r as i32;
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            if (dx * dx + dy * dy) as f32 > r * r {
                continue;
            }
            let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
            if x < 0 || y < 0 {
                continue;
            }
            let (Ok(ca), Ok(cb)) =
                (a.get_color_at(x as u32, y as u32), b.get_color_at(x as u32, y as u32))
            else {
                continue;
            };
            let d = (luma(ca.to_linear()) - luma(cb.to_linear())).abs();
            n += 1;
            sum += f64::from(d);
            if d > thr {
                bad += 1;
            }
        }
    }
    (bad as f32 / n.max(1) as f32, (sum / f64::from(n.max(1))) as f32)
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mode: Res<Mode>,
    mut hold: ResMut<Hold>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut s: Local<Verify>,
) {
    if *mode != Mode::Check {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress");
    hold.camera = true;
    if s.frame < WARMUP {
        return;
    }
    if s.started.is_none() {
        s.started = Some(Instant::now());
    }
    if let Some(shot) = SHOTS.get(s.shot) {
        if s.since == 0 {
            hold.hide_all = shot.hide_all;
            hold.hide_glass = shot.hide_glass;
            hold.edge = shot.edge;
            hold.probe = Some(Kind::Field.center() + shot.probe);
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
    let cam = (camera.0, camera.1);
    let (empty, full) = (get("empty"), get("full"));
    // 1. Each material renders.
    let mut report = String::new();
    let mut all_render = true;
    for k in KINDS {
        let c = px(cam, &window, full, k.center());
        let r = px_radius(cam, &window, full, k.center(), k.radius());
        let (changed, _) = disc_diff(empty, full, c, r, 0.02);
        let (mean, sd, _) = disc_stats(full, c, r);
        let ok = changed > 0.2 && sd > 0.02;
        all_render &= ok;
        report.push_str(&format!(
            "{} {:.0}% changed, luma {mean:.2} +- {sd:.2}{}; ",
            k.name(),
            changed * 100.0,
            if ok { "" } else { " (FLAT)" }
        ));
    }
    // 2. The force field is brighter where the cube cuts it.
    let ff = Kind::Field.center();
    let cut_c = px(cam, &window, full, ff + CUT_AT);
    let cut_r = px_radius(cam, &window, full, ff + CUT_AT, 0.38);
    let ctl_c = px(cam, &window, full, ff + CONTROL_AT);
    // What the depth glow adds: the capture with the shield's `edge_width` at its value minus the one with a
    // vanishing edge, in the disc where the cube cuts the shield, in its mirror image, and with the cube away.
    let mean = |n: &str, c: Vec2| disc_stats(get(n), c, cut_r).0;
    let (before, after) = (
        mean("full_again", cut_c) - mean("far_sharp", cut_c),
        mean("cut", cut_c) - mean("cut_sharp", cut_c),
    );
    let (ctl_before, ctl_after) = (
        mean("full_again", ctl_c) - mean("far_sharp", ctl_c),
        mean("cut", ctl_c) - mean("cut_sharp", ctl_c),
    );
    let brighter = after - before;
    let control = ctl_after - ctl_before;
    let cut_ok = brighter > 0.04 && brighter > control + 0.03;
    // 3. The glass shows the wall through it, distorted.
    let gc = px(cam, &window, full, Kind::Glass.center());
    let gr = px_radius(cam, &window, full, Kind::Glass.center(), Kind::Glass.radius()) * 0.62;
    let (mean_on, sd_on, _) = disc_stats(full, gc, gr);
    let (mean_off, sd_off, _) = disc_stats(get("no_glass"), gc, gr);
    let (_, plain_diff) = disc_diff(full, get("no_glass"), gc, gr, 0.0);
    let see_through = sd_on > 0.5 * sd_off
        && sd_on > 0.02
        && mean_on > 0.2 * mean_off
        && mean_on < 12.0 * mean_off.max(0.02);
    let distorted = plain_diff > 0.015;
    let secs = s.started.map_or(0.0, |t| t.elapsed().as_secs_f32());
    let ok = all_render && cut_ok && see_through && distorted;
    s.result = Some((
        ok,
        format!(
            "every material renders: {report}= {all_render}; the depth glow adds, where the cube cuts the shield (mean luma of the disc): \
             {before:.3} -> {after:.3} (+{brighter:.3}) against a control disc {ctl_before:.3} -> {ctl_after:.3} \
             ({control:+.3}) = {cut_ok}; the glass shows the wall through it (luma {mean_on:.3} +- {sd_on:.3} \
             against {mean_off:.3} +- {sd_off:.3} without it) and distorts it (mean difference {plain_diff:.3} per pixel) = {}; \
             check ran {secs:.1} s",
            see_through && distorted
        ),
    ));
}
