//! A grass field with 1 million blades (prism-aov.17, the "tour" from proposal §3).
//!
//! Per frame:
//! 1. `CullReset` (`FrameStart`) zeroes the per-view counts and the audit counters.
//! 2. `CullGrass` (**per view**: `#[view]` + `#[view(info)]`, `BeforePrepass`) reads the 1M
//!    blades, discards the ones outside the frustum and thins out the distant ones (widening the
//!    ones that stay), computes each one's wind gust from the `Weather` global and compacts the
//!    visible ones into the view's slot list (`visible[slot * CAP ..]`, counted in
//!    `counts[slot]`). Runs for every camera and, with `RunInShadowViews`, for every cascade of
//!    the directional shadow (per-cascade culling, side planes only).
//! 3. `GpuInstances::per_view(&visible, &counts, CAP)` + `InstancedMaterial<Grass>` draw each
//!    view's list (camera or cascade) with a surface material: `vertex()` bends each blade
//!    (lean, the kernel's gust and flutter, all read from the same `Weather`) and `surface()`
//!    gives the color, the occlusion at the root and the diffuse transmission
//!    (`features(subsurface)`). The grass casts shadows (on itself and on the terrain) and
//!    receives the trees' shadows.
//!
//! The wind is a `MaterialGlobals`: a single Bevy resource (`Weather`) that the culling kernel
//! and the material read (`globals(Weather)`), updated by the CPU every frame.
//!
//! Variables:
//! - `PRISM_GRASS_CAMERAS=2`: split screen, two cameras (each with its own list).
//! - `PRISM_GRASS_SHADOWS=cascades|camera|off`: own per-cascade culling (default), the camera's
//!   list in the cascades (`ShadowSlots::Camera`), or grass without shadows (`NotShadowCaster`).
//!
//! Check (`PRISM_EXIT_AFTER`): `AuditGrass` checks, per view, that every blade in its list is
//! inside its frustum (0 outside, for every camera and every cascade); the visible count
//! changes with the camera; the kernel echoes exactly the wind the CPU put in `Weather` on the
//! frame the readback tags (`CpuMirror::frame`, whatever the latency); three captures with the
//! camera still (wind 0 → strong → 0) show that the wind changes the image and only the wind
//! does; and a fourth, with `NotShadowCaster` on the grass, shows that the grass shadow darkens
//! the scene.
//!
//!   cargo run --release -p bevy_prism --example grass
//!   PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example grass
//!   PRISM_GRASS_CAMERAS=2 PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example grass
use bevy::asset::RenderAssetUsages;
use bevy::camera::Viewport;
use bevy::diagnostic::FrameCount;
use bevy::light::{CascadeShadowConfigBuilder, NotShadowCaster};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    mean_color,
};
use bevy_prism::prelude::*;

// Inspector script (`--features inspector`, `PRISM_INSPECTOR_CHECK=1`).
#[cfg(feature = "inspector")]
#[path = "support/grass_inspector.rs"]
mod grass_inspector;
// The UI baselines of the UX overhaul (`PRISM_UI_BENCH=1`, in `--release`).
#[cfg(feature = "inspector")]
#[path = "support/ui_bench.rs"]
mod ui_bench;

/// Blades: a jittered 1000×1000 grid.
const GRID: u32 = 1000;
const N: u32 = GRID * GRID;
/// Field side (m).
const SIDE: f32 = 64.0;
/// Blades reserved per view in the compacted list (the camera sees ≈ 345 thousand; the largest
/// cascade, ≈ 440 thousand).
const CAP: u32 = 520_000;
/// Views with a list: up to 2 cameras + 4 cascades each (the buffer only reserves the ones for
/// the requested cameras).
const SLOTS: u32 = 10;
/// Directional shadow cascades.
const CASCADES: usize = 4;
/// How far the grass casts shadows (`SHADOW_FAR` in `cull.wesl`).
const SHADOW_FAR: f32 = 40.0;
/// `stats`: wind echo, outside the frustum per slot, audited count per slot, overflow.
const STATS: usize = 2 + 2 * SLOTS as usize;

#[gpu_type(module = "grass::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct Blade {
    position: Vec3,
    height: f32,
    /// Rotation around Y.
    facing: f32,
    /// Natural lean (tip / height).
    lean: f32,
    width: f32,
    /// This blade's wind gust, written by the culling this frame.
    sway: f32,
}

/// The wind, visible in the culling kernel and in the material (`bevy_prism::globals::weather`).
#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Weather {
    wind_dir: Vec2,
    wind_strength: f32,
    time: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/seed.wesl")]
struct SeedGrass {
    #[storage(write)]
    all: GpuBuffer<Blade>,
    #[param]
    side: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/reset.wesl")]
struct CullReset {
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/cull.wesl", globals(Weather))]
struct CullGrass {
    #[storage(read)]
    all: GpuBuffer<Blade>,
    #[storage(write)]
    visible: GpuBuffer<Blade>,
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[param]
    cap: u32,
    #[view]
    view: ViewBinding,
    #[view(info)]
    info: ViewBinding,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/audit.wesl")]
struct AuditGrass {
    #[storage(read)]
    visible: GpuBuffer<Blade>,
    #[storage(read)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[param]
    cap: u32,
    #[view]
    view: ViewBinding,
    #[view(info)]
    info: ViewBinding,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/grass.wesl",
    cull = None,
    double_sided = true,
    features(subsurface),
    globals(Weather)
)]
struct Grass {
    /// The color at the root of a blade, in the shade of the others.
    #[param]
    base: LinearRgba,
    /// The color at the tip of a blade; a blade blends from `base` to `tip` along its height.
    #[param]
    tip: LinearRgba,
    /// The color a blade takes where the ground is dry (a tint on top of `base` and `tip`).
    #[param]
    dry: LinearRgba,
    /// The lists compacted by the culling, one per view (the same buffer as `GpuInstances`).
    #[storage(read)]
    blades: GpuBuffer<Blade>,
}

#[derive(Resource)]
struct Bufs {
    counts: GpuBuffer<u32>,
    stats: GpuBuffer<u32>,
    /// The 1M blades (the inspector script scrolls their table).
    #[cfg_attr(not(feature = "inspector"), allow(dead_code))]
    all: GpuBuffer<Blade>,
}

/// How the grass enters the shadows (`PRISM_GRASS_SHADOWS`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum GrassShadows {
    /// Own per-cascade culling (`RunInShadowViews`).
    Cascades,
    /// The camera's list in the cascades (`ShadowSlots::Camera`).
    Camera,
    /// No shadows (`NotShadowCaster`).
    Off,
}

impl GrassShadows {
    fn from_env() -> Self {
        match std::env::var("PRISM_GRASS_SHADOWS").as_deref() {
            Ok("camera") => Self::Camera,
            Ok("off") => Self::Off,
            _ => Self::Cascades,
        }
    }
}

/// Number of cameras (`PRISM_GRASS_CAMERAS=2`: split screen).
#[derive(Resource, Clone, Copy)]
struct Cameras(u32);

/// The grass entity (the check removes its shadow for one capture).
#[derive(Resource)]
struct GrassEntity(Entity);

/// The second split-screen camera.
#[derive(Component)]
struct SecondCamera;

/// The scene cameras (not the offscreen mode's presentation camera).
type SceneCamera = Or<(With<ExampleCaptureCamera>, With<SecondCamera>)>;

/// `true` with `PRISM_EXIT_AFTER`: runs the check (which stops the camera for ~1.5 s).
#[derive(Resource)]
struct Verifying(bool);

/// Scene clock (camera and wind), stopped during the check's captures.
#[derive(Resource, Default)]
struct SceneClock {
    t: f32,
    paused: bool,
    /// Wind forced by the check.
    wind_override: Option<f32>,
}

fn main() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — grass (1M blades)".into(),
                resolution: (1280, 720).into(),
                #[cfg(feature = "inspector")]
                present_mode: ui_bench::present_mode(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_surface_material::<Grass>()
    .add_kernel::<SeedGrass>()
    .add_kernel::<CullReset>()
    .add_kernel::<CullGrass>()
    .add_kernel::<AuditGrass>()
    .insert_resource(ClearColor(SKY))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.7, 0.8, 1.0),
        brightness: 600.0,
        ..default()
    })
    .insert_resource(Verifying(std::env::var("PRISM_EXIT_AFTER").is_ok()))
    .insert_resource(GrassShadows::from_env())
    .insert_resource(Cameras(if std::env::var("PRISM_GRASS_CAMERAS").as_deref() == Ok("2") {
        2
    } else {
        1
    }))
    .init_resource::<SceneClock>()
    .add_systems(Startup, setup)
    .add_systems(Update, (tick, fly, split_viewports, verify).chain());
    #[cfg(feature = "inspector")]
    app.insert_resource(grass_inspector::InspectorScript::from_env())
        .add_systems(Update, inspector_script.after(verify));
    #[cfg(feature = "inspector")]
    if ui_bench::enabled() {
        use bevy_prism::inspector::Panel;
        ui_bench::install(
            &mut app,
            &[
                Panel::Materials,
                Panel::Compute,
                Panel::Buffers,
                Panel::Textures,
                Panel::Graph,
                Panel::Errors,
                Panel::Nodes,
            ],
        );
    }
    app.insert_resource(record_preset());
    app.run()
}

/// The inspector script, with the scene stopped and no wind (comparable captures).
#[cfg(feature = "inspector")]
fn inspector_script(world: &mut World) {
    let frame = world.resource::<FrameCount>().0;
    if frame == grass_inspector::START
        && world.resource::<grass_inspector::InspectorScript>().enabled
    {
        let mut clock = world.resource_mut::<SceneClock>();
        clock.paused = true;
        clock.wind_override = Some(0.0);
    }
    let blades = world.resource::<Bufs>().all.id();
    grass_inspector::run(world, frame, &grass_inspector::GrassRefs { blades });
    // The script's verdict is merged into the check's (`verify` runs earlier, in the same frame).
    let script = world.resource::<grass_inspector::InspectorScript>();
    if script.enabled {
        let (sok, text) = script.verdict();
        let mut check = world.resource_mut::<ExampleCheck>();
        if let Some((ok, detail)) = check.verdict().map(|(o, d)| (o, d.to_string())) {
            check.set(ok && sok, format!("{detail} | {text}"));
        }
    }
}

const SKY: Color = Color::srgb(0.62, 0.72, 0.84);

/// Terrain height (the same formula as in `shaders/grass/seed.wesl`).
fn terrain_height(x: f32, z: f32) -> f32 {
    1.6 * (x * 0.045 + 1.3).sin() * (z * 0.05 + 0.4).sin()
        + 0.7 * (x * 0.11 - z * 0.07).sin()
        + 0.25 * (x * 0.31 + z * 0.23).sin()
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut grass: ResMut<Assets<Grass>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    shadows: Res<GrassShadows>,
    cameras: Res<Cameras>,
) {
    let all = gpu.buffer_uninit::<Blade>(u64::from(N));
    // One list of `CAP` blades per view slot (cameras and cascades).
    let slots = cameras.0 * (1 + CASCADES as u32);
    let visible = gpu.buffer_uninit::<Blade>(u64::from(slots * CAP));
    let counts = gpu.buffer(vec![0u32; slots as usize]);
    let stats = gpu.buffer(vec![0u32; STATS]);

    commands.spawn((
        SeedGrass { all: all.clone(), side: SIDE },
        Dispatch::per_element(&all),
        RunOnce,
    ));
    commands.spawn((
        CullReset { counts: counts.clone(), stats: stats.clone() },
        Dispatch::per_element(&stats),
        GpuStage::FrameStart,
    ));
    let mut cull = commands.spawn((
        CullGrass {
            all: all.clone(),
            visible: visible.clone(),
            counts: counts.clone(),
            stats: stats.clone(),
            cap: CAP,
            view: ViewBinding,
            info: ViewBinding,
        },
        Dispatch::per_element(&all),
        GpuStage::BeforePrepass,
    ));
    if *shadows == GrassShadows::Cascades {
        cull.insert(RunInShadowViews);
    }
    // The audit (check) runs on every view that has a list.
    let mut audit = commands.spawn((
        AuditGrass {
            visible: visible.clone(),
            counts: counts.clone(),
            stats: stats.clone(),
            cap: CAP,
            view: ViewBinding,
            info: ViewBinding,
        },
        Dispatch::threads(CAP),
        GpuStage::BeforePrepass,
    ));
    if *shadows == GrassShadows::Cascades {
        audit.insert(RunInShadowViews);
    }
    commands.spawn(CpuMirror::new(&counts));
    commands.spawn(CpuMirror::new(&stats));

    let material = grass.add(Grass {
        base: LinearRgba::rgb(0.012, 0.035, 0.006),
        tip: LinearRgba::rgb(0.16, 0.32, 0.035),
        dry: LinearRgba::rgb(0.32, 0.27, 0.08),
        blades: visible.clone(),
    });
    let shadow_slots =
        if *shadows == GrassShadows::Camera { ShadowSlots::Camera } else { ShadowSlots::Own };
    let mut g = commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        GpuInstances::per_view(&visible, &counts, CAP).with_shadow_slots(shadow_slots),
        InstancedMaterial::new(material),
    ));
    if *shadows == GrassShadows::Off {
        g.insert(NotShadowCaster);
    }
    let grass_id = g.id();
    commands.insert_resource(GrassEntity(grass_id));
    commands.insert_resource(Bufs { counts, stats, all: all.clone() });

    commands.spawn((
        Mesh3d(meshes.add(terrain_mesh())),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.26, 0.33, 0.1), // from afar, the same tone as the grass
            perceptual_roughness: 1.0,
            reflectance: 0.2,
            ..default()
        })),
    ));
    spawn_trees(&mut commands, &mut meshes, &mut standard);
    commands.spawn((
        DirectionalLight {
            illuminance: 25_000.0,
            color: Color::srgb(1.0, 0.85, 0.65),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(14.0, 7.0, 15.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            num_cascades: CASCADES,
            first_cascade_far_bound: 6.0,
            maximum_distance: SHADOW_FAR,
            ..default()
        }
        .build(),
    ));
    for i in 0..cameras.0 {
        let mut cam = commands.spawn((
            Camera3d::default(),
            Camera { order: i as isize, ..default() },
            Projection::Perspective(PerspectiveProjection { fov: 55f32.to_radians(), ..default() }),
            Transform::from_xyz(0.0, 3.0, 14.0).looking_at(Vec3::ZERO, Vec3::Y),
            DistanceFog {
                color: SKY,
                directional_light_color: Color::NONE,
                directional_light_exponent: 8.0,
                falloff: FogFalloff::Linear { start: 16.0, end: 75.0 },
            },
        ));
        if i == 0 {
            cam.insert(ExampleCaptureCamera);
        } else {
            cam.insert(SecondCamera);
        }
    }
}

/// A few trees (trunk + a crown of spheres) scattered over the field: their shadows fall on the
/// grass.
fn spawn_trees(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    standard: &mut Assets<StandardMaterial>,
) {
    let trunk = meshes.add(Cylinder::new(0.14, 1.0));
    let crown = meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap());
    let bark = standard.add(StandardMaterial {
        base_color: Color::srgb(0.20, 0.14, 0.09),
        perceptual_roughness: 0.95,
        ..default()
    });
    let leaves = standard.add(StandardMaterial {
        base_color: Color::srgb(0.13, 0.26, 0.06),
        perceptual_roughness: 0.85,
        ..default()
    });
    // (position, height)
    let trees = [
        (Vec2::new(2.5, 7.5), 5.2),
        (Vec2::new(-3.0, 7.0), 6.0),
        (Vec2::new(1.5, -6.5), 5.6),
        (Vec2::new(-11.0, -4.0), 6.4),
        (Vec2::new(-16.0, 12.0), 5.8),
        (Vec2::new(12.0, -14.0), 6.2),
        (Vec2::new(19.0, 11.0), 5.0),
    ];
    // Crown blobs: offset (in crown units) and relative radius.
    let blobs = [
        (Vec3::new(0.0, 0.25, 0.0), 0.75),
        (Vec3::new(0.55, -0.05, 0.2), 0.55),
        (Vec3::new(-0.5, 0.0, -0.25), 0.58),
        (Vec3::new(0.1, -0.15, 0.6), 0.5),
        (Vec3::new(-0.15, -0.1, -0.6), 0.5),
        (Vec3::new(0.2, 0.75, 0.1), 0.45),
    ];
    for (i, (p, h)) in trees.into_iter().enumerate() {
        let ground = terrain_height(p.x, p.y);
        let trunk_h = h * 0.62;
        commands.spawn((
            Mesh3d(trunk.clone()),
            MeshMaterial3d(bark.clone()),
            Transform::from_xyz(p.x, ground + trunk_h * 0.5 - 0.1, p.y)
                .with_scale(Vec3::new(1.0, trunk_h, 1.0)),
        ));
        let size = h * 0.3;
        let center = Vec3::new(p.x, ground + trunk_h + size * 0.35, p.y);
        let turn = Quat::from_rotation_y(i as f32 * 1.9);
        for (off, r) in blobs {
            commands.spawn((
                Mesh3d(crown.clone()),
                MeshMaterial3d(leaves.clone()),
                Transform::from_translation(center + turn * off * size)
                    .with_rotation(turn)
                    .with_scale(Vec3::splat(r * size)),
            ));
        }
    }
}

/// Split screen: each camera in its half of its own target (the window or the check's offscreen
/// image, which may have a different size than the window).
fn split_viewports(
    cameras: Res<Cameras>,
    mut q: Query<(&mut Camera, Has<SecondCamera>), SceneCamera>,
) {
    if cameras.0 < 2 {
        return;
    }
    for (mut cam, second) in &mut q {
        let Some(size) = cam.physical_target_size() else { continue };
        let half = UVec2::new(size.x / 2, size.y);
        let pos = if second { UVec2::new(size.x / 2, 0) } else { UVec2::ZERO };
        let vp = Viewport { physical_position: pos, physical_size: half, ..default() };
        if cam
            .viewport
            .as_ref()
            .is_none_or(|v| v.physical_position != pos || v.physical_size != half)
        {
            cam.viewport = Some(vp);
        }
    }
}

/// Scene clock and the wind (gusts that grow and fade every ~9 s).
fn tick(time: Res<Time>, mut clock: ResMut<SceneClock>, mut weather: ResMut<Weather>) {
    if !clock.paused {
        clock.t += time.delta_secs();
    }
    let t = clock.t;
    let dir = Vec2::from_angle(0.6 + 0.25 * (t * 0.05).sin());
    let strength = clock.wind_override.unwrap_or(0.55 + 0.35 * (t * 0.7).sin() * (t * 0.23).cos());
    *weather = Weather { wind_dir: dir, wind_strength: strength, time: t };
}

/// Cameras in a slow orbit ~2.4 m above the ground, looking at the center of the field (the
/// second, split-screen one, on the opposite side and farther away).
fn fly(
    clock: Res<SceneClock>,
    mut cameras: Query<(&mut Transform, Has<SecondCamera>), SceneCamera>,
) {
    for (mut t, second) in &mut cameras {
        let (phase, radius) = if second { (std::f32::consts::PI * 0.8, 22.0) } else { (0.0, 15.0) };
        let a = clock.t * std::f32::consts::TAU / 70.0 + phase;
        let p = Vec2::new(a.cos(), a.sin()) * radius;
        let eye = Vec3::new(p.x, terrain_height(p.x, p.y) + 2.4, p.y);
        let target =
            Vec3::new(-p.x * 0.4, terrain_height(-p.x * 0.4, -p.y * 0.4) + 0.4, -p.y * 0.4);
        *t = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    }
}

const SHOT_CALM: u32 = 110;
const SHOT_WINDY: u32 = 150;
const SHOT_CALM2: u32 = 190;
/// Capture with the grass not casting shadows (`NotShadowCaster`), wind 0.
const SHOT_NOSHADOW: u32 = 230;

#[derive(Default)]
struct Seen {
    frame: u32,
    /// Counts for each camera (per camera slot).
    counts: Vec<Vec<u32>>,
    max_outside: Vec<u32>,
    /// Largest cascade list seen and the largest "outside the frustum" in the cascades.
    max_cascade: u32,
    min_cascade: u32,
    cascade_outside: u32,
    /// Blades that did not fit in a list (`CAP`).
    overflow: u32,
    /// Wind set by the CPU on each recent frame (`FrameCount`, wind).
    winds: std::collections::VecDeque<(u32, f32)>,
    /// `CpuMirror::updates` of `stats` already checked (each readback is checked once).
    stats_update: u64,
    echo_ok: u32,
    echo_bad: u32,
    /// Largest age (frames) of a checked readback.
    echo_age: u32,
    /// (wind changes, 0→0 changes, foreground green, grass shadow darkens).
    pixels: Option<(f32, f32, f32, f32)>,
}

/// Mean luminance difference (sampled every 4 px) in the bottom half of the two captures.
fn lower_half_diff(a: &Image, b: &Image) -> f32 {
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    let (mut sum, mut n) = (0.0, 0u32);
    for y in (h / 2..h).step_by(4) {
        for x in (0..w).step_by(4) {
            if let (Ok(p), Ok(q)) = (a.get_color_at(x, y), b.get_color_at(x, y)) {
                let (p, q) = (p.to_linear(), q.to_linear());
                sum += (p.red - q.red).abs() + (p.green - q.green).abs() + (p.blue - q.blue).abs();
                n += 1;
            }
        }
    }
    sum / n.max(1) as f32
}

/// Mean luminance (linear, sampled every 4 px) of the bottom half.
fn lower_half_luma(a: &Image) -> f32 {
    let (w, h) = (a.width(), a.height());
    let (mut sum, mut n) = (0.0, 0u32);
    for y in (h / 2..h).step_by(4) {
        for x in (0..w).step_by(4) {
            if let Ok(p) = a.get_color_at(x, y) {
                let p = p.to_linear();
                sum += 0.2126 * p.red + 0.7152 * p.green + 0.0722 * p.blue;
                n += 1;
            }
        }
    }
    sum / n.max(1) as f32
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    verifying: Res<Verifying>,
    shadows: Res<GrassShadows>,
    cameras: Res<Cameras>,
    grass_entity: Res<GrassEntity>,
    mut clock: ResMut<SceneClock>,
    weather: Res<Weather>,
    mut caps: ResMut<ExampleCaptures>,
    bufs: Res<Bufs>,
    mirrors: Query<&CpuMirror<u32>>,
    graph: Res<PrismGraph>,
    lag: Res<bevy_prism::material::consumer::MaterialGraphReport>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    frame: Res<FrameCount>,
    mut s: Local<Seen>,
) {
    let cams = cameras.0 as usize;
    s.frame += 1;
    if s.counts.len() != cams {
        s.counts = vec![Vec::new(); cams];
        s.max_outside = vec![0; cams];
        s.min_cascade = u32::MAX;
    }
    // `tick` runs earlier, this frame: this is the wind that this frame's render (tagged with
    // this `FrameCount` by the readback) takes to the GPU.
    s.winds.push_back((frame.0, weather.wind_strength));
    if s.winds.len() > 600 {
        s.winds.pop_front();
    }
    let mirror = |b: &GpuBuffer<u32>| mirrors.iter().find(|m| m.buffer() == b);
    let read = |b: &GpuBuffer<u32>| mirror(b)?.latest().map(<[u32]>::to_vec);
    let (Some(counts), Some(stats)) = (read(&bufs.counts), read(&bufs.stats)) else { return };
    let stats_mirror = mirror(&bufs.stats).expect("stats mirror");
    let (stats_frame, stats_update) = (stats_mirror.frame(), stats_mirror.updates());
    // Same layout as the shaders: `arrayLength(&counts)` slots.
    let slots = counts.len();
    let (outside, audited) = (&stats[1..1 + slots], &stats[1 + slots..1 + 2 * slots]);
    if counts[0] > 0 {
        for c in 0..cams {
            s.counts[c].push(counts[c]);
            s.max_outside[c] = s.max_outside[c].max(outside[c]);
        }
        // Cascade slots: after the cameras (`PrismViewSlots`).
        if *shadows == GrassShadows::Cascades {
            for slot in cams..(cams + CASCADES * cams).min(slots) {
                s.max_cascade = s.max_cascade.max(audited[slot]);
                s.min_cascade = s.min_cascade.min(audited[slot]);
                s.cascade_outside = s.cascade_outside.max(outside[slot]);
            }
        }
        s.overflow = s.overflow.max(stats[1 + 2 * slots]);
        // Wind echo: only new readbacks (the mirror repeats the last one until the next one
        // arrives), compared bit for bit with the wind of the tagged frame. Not a fixed window of
        // recent frames: the readback latency varies (2–4 frames normally, up to ~10 at the
        // start without vsync, with the CPU ahead of the GPU) and a short window failed correct
        // echoes.
        if stats_update != s.stats_update {
            s.stats_update = stats_update;
            let echo = stats[0];
            let cpu = s.winds.iter().find(|(f, _)| *f == stats_frame).map(|(_, w)| w.to_bits());
            if cpu == Some(echo) {
                s.echo_ok += 1;
                s.echo_age = s.echo_age.max(frame.0.saturating_sub(stats_frame));
            } else {
                s.echo_bad += 1;
                warn!(
                    "wind echo: the kernel saw {} in the readback of frame {stats_frame}, the CPU set {:?}",
                    f32::from_bits(echo),
                    cpu.map(f32::from_bits)
                );
            }
        }
    }
    window.title = format!("Prism grass: {} of {N} blades visible", counts[0]);

    // Captures only with one camera (the split-screen one is not captured).
    let shots = verifying.0 && cams == 1;
    if shots {
        match s.frame {
            f if f == SHOT_CALM - 20 => {
                clock.paused = true;
                clock.wind_override = Some(0.0);
            }
            SHOT_CALM => caps.request(&mut commands, "calm"),
            f if f == SHOT_CALM + 1 => clock.wind_override = Some(1.2),
            SHOT_WINDY => caps.request(&mut commands, "windy"),
            f if f == SHOT_WINDY + 1 => clock.wind_override = Some(0.0),
            SHOT_CALM2 => caps.request(&mut commands, "calm2"),
            f if f == SHOT_CALM2 + 1 => {
                commands.entity(grass_entity.0).insert(NotShadowCaster);
            }
            SHOT_NOSHADOW => caps.request(&mut commands, "noshadow"),
            f if f == SHOT_NOSHADOW + 1 => {
                if *shadows != GrassShadows::Off {
                    commands.entity(grass_entity.0).remove::<NotShadowCaster>();
                }
                clock.paused = false;
                clock.wind_override = None;
            }
            _ => {}
        }
        if s.pixels.is_none()
            && let (Some(a), Some(b), Some(c), Some(d)) =
                (caps.get("calm"), caps.get("windy"), caps.get("calm2"), caps.get("noshadow"))
        {
            let center = Vec2::new(a.width() as f32 * 0.5, a.height() as f32 * 0.8);
            let g = mean_color(a, center, a.width() as f32 * 0.05);
            let green = g.green - 0.5 * (g.red + g.blue);
            let darker = lower_half_luma(d) / lower_half_luma(c).max(1e-6);
            s.pixels = Some((lower_half_diff(a, b), lower_half_diff(a, c), green, darker));
        }
    }

    let stats_of = |v: &Vec<u32>| {
        let mut d = v.clone();
        d.sort_unstable();
        d.dedup();
        (v.iter().copied().min().unwrap_or(0), v.iter().copied().max().unwrap_or(0), d.len())
    };
    let mut cams_ok = true;
    let mut cam_text = Vec::new();
    for c in 0..cams {
        let (min, max, distinct) = stats_of(&s.counts[c]);
        cams_ok &= s.counts[c].len() >= 30
            && min > N / 100
            && max < CAP
            && distinct >= 5
            && s.max_outside[c] == 0;
        cam_text.push(format!(
            "camera {c}: visible {min}..{max} ({distinct} counts), outside the frustum {}",
            s.max_outside[c]
        ));
    }
    let shadow_ok = match *shadows {
        GrassShadows::Cascades => {
            s.cascade_outside == 0 && s.min_cascade > 0 && s.min_cascade != u32::MAX
        }
        _ => true,
    };
    let shadow_text = match *shadows {
        GrassShadows::Cascades => format!(
            "; cascades: lists {}..{} blades, outside the frustum {}",
            if s.min_cascade == u32::MAX { 0 } else { s.min_cascade },
            s.max_cascade,
            s.cascade_outside
        ),
        GrassShadows::Camera => "; shadows with the camera list".into(),
        GrassShadows::Off => "; grass without shadows".into(),
    };
    let (pix_ok, pix) = match s.pixels {
        Some((wind, same, green, darker)) => (
            wind > 4.0 * same.max(1e-4)
                && wind > 0.01
                && green > 0.005
                && (*shadows == GrassShadows::Off || darker > 1.03),
            format!(
                "; captures: wind 0→1.2 changes {wind:.4}, 0→0 changes {same:.5}, foreground \
                 green {green:+.3}, without the grass shadow ×{darker:.3} brighter"
            ),
        ),
        None => (!shots, String::new()),
    };
    let ok = cams_ok
        && shadow_ok
        && s.overflow == 0
        && s.echo_bad == 0
        && s.echo_ok > 0
        && lag.lagging.is_empty()
        && !graph.has_errors()
        && pix_ok;
    check.set(
        ok,
        format!(
            "{} frames: {}{shadow_text}; list overflow: {}; wind echo in the kernel: {} ok, {} \
             wrong (readbacks up to {} frames old); lagging materials: {}{pix}",
            s.counts.first().map_or(0, Vec::len),
            cam_text.join("; "),
            s.overflow,
            s.echo_ok,
            s.echo_bad,
            s.echo_age,
            lag.lagging.len()
        ),
    );
}

/// A blade: 4 segments + the tip (9 vertices, 7 triangles), `x ∈ [-0.5, 0.5]` tapering,
/// `y ∈ [0, 1]`. `vertex()` scales, bends and positions it.
fn blade_mesh() -> Mesh {
    let ys = [0.0f32, 0.3, 0.55, 0.78];
    let mut pos = Vec::new();
    for y in ys {
        let w = 0.5 * (1.0 - y).powf(0.7);
        pos.push([-w, y, 0.0]);
        pos.push([w, y, 0.0]);
    }
    pos.push([0.0, 1.0, 0.0]);
    let mut idx: Vec<u32> = Vec::new();
    for s in 0..3u32 {
        let (a, b, c, d) = (2 * s, 2 * s + 1, 2 * s + 2, 2 * s + 3);
        idx.extend([a, b, d, a, d, c]);
    }
    idx.extend([6, 7, 8]);
    let normals = vec![[0.0, 0.0, 1.0]; pos.len()];
    let uvs: Vec<[f32; 2]> = pos.iter().map(|p| [p[0] + 0.5, p[1]]).collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(idx))
}

/// 200×200 m terrain with the same height as the kernel that seeds the grass.
fn terrain_mesh() -> Mesh {
    let mut mesh = Plane3d::default().mesh().size(200.0, 200.0).subdivisions(199).build();
    if let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in pos.iter_mut() {
            p[1] = terrain_height(p[0], p[2]);
        }
    }
    mesh.compute_normals();
    mesh
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(8.0).warmup(2.0).xfade(1.5).camera(|t, period, tf, _| {
        // The `fly` orbit, swung back and forth so the loop closes.
        let a = 0.2 + 0.5 * (std::f32::consts::TAU * t / period).sin();
        let p = Vec2::new(a.cos(), a.sin()) * 15.0;
        let eye = Vec3::new(p.x, terrain_height(p.x, p.y) + 2.4, p.y);
        let target =
            Vec3::new(-p.x * 0.4, terrain_height(-p.x * 0.4, -p.y * 0.4) + 0.4, -p.y * 0.4);
        *tf = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    })
}
