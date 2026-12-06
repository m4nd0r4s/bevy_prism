//! `firefly_meadow` (showcase, prism-cdw.4): a night meadow where 3 900 fireflies flock over a million
//! blades of grass, follow the cursor, and light the grass where they land. Original and procedural.
//!
//! - **The grass**: 1M blades seeded once, culled per view by a kernel that reads the `Meadow` global and
//!   drawn instanced by a material, as in `grass` (`GpuInstances::per_view` + `InstancedMaterial`).
//! - **The fireflies** (`assets/vfx/firefly.wesl`): one particle type, three instances
//!   (`ParticleEmitter::of(&FIREFLY).with_params(..)`), so they share **one neighbours grid** (a 2D one, on
//!   the ground plane): each flock-mate steers by separation, alignment and cohesion over the
//!   neighbours the grid finds, and the three swarms mix. The **per-instance params** are the swarm's
//!   tint (`in.instance.params[0]`), which the module's `update()` turns into the firefly's blinking
//!   color. They are drawn as billboards of a `StdParticleMaterial` that is lit (the moon's
//!   directional light, cheap lighting) and emissive (HDR, so the bloom takes them).
//! - **The cursor**: a `ForceField::attractor` entity follows the cursor on a plane over the meadow (move
//!   the mouse over the window; without a cursor, and in a recording, it follows a path); the module
//!   reads it through the generated `wind()`.
//! - **GPU events light the grass**: every so often a firefly dives; the ground's `ParticleCollider`
//!   sticks it, its `on_collide` hook starts its rest and writes a typed `Landing` event, which reaches
//!   Bevy as a `ParticleEvent<Landing>` about two frames later. The example keeps the 32 latest landings
//!   in the `Meadow` global (position and a level that decays), and the culling kernel gives every
//!   blade within a meter of one a `glow` that the material turns into HDR light. Eight point lights
//!   follow the newest landings, so the ground and the blades are lit for real too.
//!
//! Check (`PRISM_EXIT_AFTER=480`, fixed 1/60 s step), by counters and by reading things back:
//! 1. **neighbours are found**: the mean number of neighbours a flying firefly sees (its `seen` field);
//! 2. **the cursor attracts**: the fireflies near a point that the attractor moves to, before and after;
//! 3. **events are delivered**: landings happened, every typed event that was written was delivered, none lost;
//! 4. **blades light up near landings**: the culling kernel counts the blades that glow; some do after the
//!    landings, and none do in a window where the example withholds the events from the grass (the
//!    lighting comes from the events);
//! 5. **timing**: the GPU time of a frame stays under a budget.
//!
//! `PRISM_MEADOW_FREE=1` with `PRISM_EXIT_AFTER=N` and `PRISM_SCREENSHOT=file.png` takes a picture of the
//! free-running meadow instead of running the check.
//!
//!   cargo run --release -p bevy_prism --example firefly_meadow
//!   PRISM_EXIT_AFTER=480 cargo run --release -p bevy_prism --example firefly_meadow   # exits and prints PASS
//!   scripts/record.sh firefly_meadow
use std::f32::consts::TAU;
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::diagnostic::FrameCount;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, RecordClock, RecordPreset,
    fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::types::ParticleCore;
use bevy_prism::particles::{Collide, ParticleEvent, Spawn};
use bevy_prism::prelude::*;

#[path = "support/look.rs"]
mod look;

static FIREFLY: EmitterType = EmitterType::new("firefly");

/// Blades: a jittered 1000x1000 grid over `REGION`, `(x0, z0, x1, z1)`.
const GRID: u32 = 1000;
const N: u32 = GRID * GRID;
const REGION: Vec4 = Vec4::new(-30.0, -50.0, 30.0, 14.0);
/// Blades reserved in the view's compacted list, and the views it is laid out for (the camera and the
/// moon's four cascades, which do not draw it).
const CAP: u32 = 380_000;
const SLOTS: u32 = 5;
/// `stats`: wind echo, overflow, blades glowing above 0.25, sum of the glow x 1000.
const STATS: usize = 4;

const LOOP: f32 = 10.0;
const FRAME: f32 = 1.0 / 60.0;
/// The three swarms: where they start and their tint (`rgb`; `w` is the swarm's index).
const SWARMS: [(Vec3, Vec4); 3] = [
    (Vec3::new(-6.0, 0.0, -6.0), Vec4::new(0.7, 1.0, 0.22, 0.0)),
    (Vec3::new(6.0, 0.0, -11.0), Vec4::new(1.0, 0.68, 0.18, 1.0)),
    (Vec3::new(0.0, 0.0, -18.0), Vec4::new(0.35, 1.0, 0.85, 2.0)),
];
const PER_SWARM: u32 = 1300;

#[gpu_type(module = "meadow::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct Blade {
    position: Vec3,
    height: f32,
    facing: f32,
    lean: f32,
    width: f32,
    /// This blade's wind gust, written by the culling this frame.
    sway: f32,
    /// How much the landings around it light it, written by the culling this frame.
    glow: f32,
}

/// The scene's global: a gentle wind, the clock and **the 32 latest landings** (`xyz` and a level the CPU
/// decays every frame). The culling kernel and the grass material read it.
#[derive(MaterialGlobals, Resource, Clone)]
struct Meadow {
    dir: Vec2,
    strength: f32,
    time: f32,
    glows: [Vec4; 32],
}

impl Default for Meadow {
    fn default() -> Self {
        Self { dir: Vec2::X, strength: 0.4, time: 0.0, glows: [Vec4::ZERO; 32] }
    }
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/firefly_meadow/seed.wesl")]
struct SeedMeadow {
    #[storage(write)]
    all: GpuBuffer<Blade>,
    #[param]
    region: Vec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/firefly_meadow/reset.wesl")]
struct ResetMeadow {
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/firefly_meadow/cull.wesl", globals(Meadow))]
struct CullMeadow {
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

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/meadow_grass.wesl",
    cull = None,
    double_sided = true,
    shadows = false,
    features(subsurface),
    globals(Meadow)
)]
struct MeadowGrass {
    #[param]
    base: LinearRgba,
    #[param]
    tip: LinearRgba,
    /// The color of the glow of a landing.
    #[param]
    glow: LinearRgba,
    #[storage(read)]
    blades: GpuBuffer<Blade>,
}

/// A firefly: the standard fields, a phase, how long it still rests and how many neighbours it saw.
#[derive(ParticleLayout, Clone, Copy)]
struct Fly {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    phase: f32,
    rest: f32,
    seen: f32,
}

/// What a landing tells the CPU.
#[gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Landing {
    /// The swarm's index.
    swarm: f32,
    /// Speed it landed with (m/s).
    speed: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    layout = Fly,
    shader = "vfx/firefly.wesl",
    capacity = 1536,
    immortal,
    fields,
    collide = Colliders,
    on_collide,
    events(Landing, capacity = 1024),
    neighbors(radius = 1.6, dim = 64, plane = xz)
)]
struct Fireflies {
    #[param]
    radius: f32,
    #[param]
    separation: f32,
    #[param]
    alignment: f32,
    #[param]
    cohesion: f32,
    #[param]
    min_speed: f32,
    #[param]
    max_speed: f32,
    #[param]
    spread: f32,
    /// The flock's home and how far from it they may go.
    #[param]
    center: Vec3,
    #[param]
    radius_limit: f32,
    /// The chance, per window of a few seconds, that a low flier dives.
    #[param]
    dive_chance: f32,
}

#[derive(Resource, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Free,
    Record,
    Check,
}

#[derive(Resource, Default)]
struct Scene {
    clock: f32,
}

/// The cursor's attractor.
#[derive(Component)]
struct Attractor;

/// The little orb that sits on the attractor.
#[derive(Component)]
struct OrbOfAttractor;

/// One of the point lights that follow the newest landings (0 is the newest).
#[derive(Component)]
struct LandingLight(usize);

/// The 32 latest landings: where, and when (scene clock).
#[derive(Resource, Default)]
struct Landings {
    ring: Vec<(Vec3, f32)>,
    next: usize,
    total: u32,
    by_swarm: [u32; 3],
}

#[derive(Resource)]
struct Bufs {
    stats: GpuBuffer<u32>,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_MEADOW_FREE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — firefly_meadow".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_surface_material::<MeadowGrass>()
    .add_surface_material::<look::SkyDome>()
    .add_kernel::<SeedMeadow>()
    .add_kernel::<ResetMeadow>()
    .add_kernel::<CullMeadow>()
    .add_vfx_module::<Fireflies>()
    .insert_resource(mode)
    .insert_resource(ClearColor(Color::srgb(0.01, 0.015, 0.03)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.4, 0.55, 1.0),
        brightness: 80.0,
        ..default()
    })
    .insert_resource(PrismTimingSettings { enabled: mode == Mode::Check, diagnostics: false })
    .init_resource::<Meadow>()
    .init_resource::<Scene>()
    .init_resource::<Landings>()
    .init_resource::<Script>()
    .add_systems(Startup, (setup, scene))
    .add_systems(
        Update,
        (tick, fly_camera, move_attractor, landings, look::sky_follow, hud, script, verify).chain(),
    )
    .insert_resource(record_preset());
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The camera, the cursor and the clock
// ---------------------------------------------------------------------------------------------

/// Camera `t` seconds into a loop of `period`: a low, slow drift through the grass, looking across
/// the meadow. Periodic.
fn camera_pose(t: f32, period: f32) -> Transform {
    let a = TAU * t / period.max(1e-3);
    let eye =
        Vec3::new(-2.5 + 2.2 * a.sin(), 1.15 + 0.05 * (2.0 * a).sin(), 7.0 - 1.2 * (1.0 - a.cos()));
    let target = Vec3::new(1.0 + 1.5 * a.sin(), 1.15, -12.0);
    Transform::from_translation(eye).looking_at(target, Vec3::Y)
}

/// Where the attractor is at `t` when nobody moves the mouse: a lazy loop over the meadow.
fn attractor_path(t: f32) -> Vec3 {
    let a = TAU * t / LOOP;
    Vec3::new(3.0 + 7.0 * a.cos(), 1.2 + 0.4 * (2.0 * a).sin(), -12.0 + 6.0 * a.sin())
}

/// The check mutes the lighting for a while (the landings are still counted, but the grass is told
/// nothing): while it is muted no blade may glow, and after it some must. A control for "the glow
/// comes from the events".
const MUTE: std::ops::Range<u32> = 60..140;
/// The frames of the muted window the check reads (the readback is a few frames behind).
const MUTED_READS: std::ops::Range<u32> = 75..135;

/// The check's attractor: here, then (from `MOVE_AT`) over there.
const MOVE_AT: u32 = 160;
const SPOT_A: Vec3 = Vec3::new(10.0, 1.2, -8.0);
const SPOT_B: Vec3 = Vec3::new(-6.0, 1.2, -22.0);

fn tick(
    time: Res<Time>,
    mode: Res<Mode>,
    rec: Res<RecordClock>,
    mut scene: ResMut<Scene>,
    mut meadow: ResMut<Meadow>,
) {
    scene.clock += time.delta_secs();
    let t = match *mode {
        Mode::Record => rec.t.unwrap_or(0.0),
        _ => scene.clock,
    };
    // A soft wind that breathes.
    meadow.dir = Vec2::from_angle(0.5 + 0.2 * (TAU * t / LOOP).sin());
    meadow.strength = 0.4 + 0.18 * (TAU * 2.0 * t / LOOP).sin();
    meadow.time = scene.clock;
}

fn fly_camera(
    scene: Res<Scene>,
    mode: Res<Mode>,
    mut cam: Single<&mut Transform, With<ExampleCaptureCamera>>,
) {
    // A recording's preset drives the camera; otherwise it follows its path on the scene clock.
    if *mode != Mode::Record {
        **cam = camera_pose(scene.clock, 40.0);
    }
}

/// The attractor goes where the cursor points on a plane over the meadow, or along its path.
#[allow(clippy::too_many_arguments)]
fn move_attractor(
    mode: Res<Mode>,
    scene: Res<Scene>,
    rec: Res<RecordClock>,
    frame: Res<FrameCount>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    mut attractor: Single<&mut Transform, With<Attractor>>,
    mut orb: Single<&mut Transform, (With<OrbOfAttractor>, Without<Attractor>)>,
) {
    let scripted = match *mode {
        Mode::Check => Some(if frame.0 < MOVE_AT { SPOT_A } else { SPOT_B }),
        Mode::Record => Some(attractor_path(rec.t.unwrap_or(0.0))),
        Mode::Free => None,
    };
    let cursor = window.cursor_position().and_then(|c| {
        let ray = camera.0.viewport_to_world(camera.1, c).ok()?;
        let hit = ray.intersect_plane(Vec3::new(0.0, 1.2, 0.0), InfinitePlane3d::new(Vec3::Y))?;
        let p = ray.get_point(hit);
        // Not behind the camera and not off the meadow.
        (hit > 0.0 && p.xz().length() < 45.0).then_some(p)
    });
    let target = scripted.or(cursor).unwrap_or_else(|| attractor_path(scene.clock));
    attractor.translation = attractor.translation.lerp(target, 0.25);
    orb.translation = attractor.translation;
}

// ---------------------------------------------------------------------------------------------
// The landings: GPU events -> the global the grass reads
// ---------------------------------------------------------------------------------------------

/// A landing's glow: it rises in 0.15 s and fades over a few seconds.
fn glow_level(age: f32) -> f32 {
    (age / 0.15).clamp(0.0, 1.0) * (-(age - 0.15).max(0.0) / 3.4).exp()
}

/// Reads the typed events, keeps the 32 latest landings in `Meadow.glows` with a level that decays,
/// and puts the point lights on the newest.
fn landings(
    mut hits: MessageReader<ParticleEvent<Landing>>,
    mode: Res<Mode>,
    frame: Res<FrameCount>,
    scene: Res<Scene>,
    mut landed: ResMut<Landings>,
    mut meadow: ResMut<Meadow>,
    mut lights: Query<(&LandingLight, &mut PointLight, &mut Transform)>,
) {
    let now = scene.clock;
    let muted = *mode == Mode::Check && MUTE.contains(&frame.0);
    if muted {
        landed.ring.clear();
        landed.next = 0;
    }
    for e in hits.read() {
        landed.total += 1;
        landed.by_swarm[(e.payload.swarm as usize).min(2)] += 1;
        if muted {
            continue;
        }
        let slot = landed.next % 32;
        if landed.ring.len() < 32 {
            landed.ring.push((e.position, now));
        } else {
            landed.ring[slot] = (e.position, now);
        }
        landed.next += 1;
    }
    for i in 0..32 {
        meadow.glows[i] = match landed.ring.get(i) {
            Some(&(pos, t0)) => pos.extend(glow_level(now - t0)),
            None => Vec4::ZERO,
        };
    }
    // The point lights follow the newest landings.
    for (light, mut pl, mut tf) in &mut lights {
        let Some(idx) = landed.next.checked_sub(1 + light.0) else {
            pl.intensity = 0.0;
            continue;
        };
        let (pos, t0) = landed.ring[idx % 32];
        tf.translation = pos + Vec3::Y * 0.3;
        pl.intensity = glow_level(now - t0) * 60_000.0;
    }
}

fn hud(
    landed: Res<Landings>,
    types: Res<ParticleTypes>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut n: Local<u32>,
) {
    *n += 1;
    if !(*n).is_multiple_of(20) {
        return;
    }
    let c = types.counters(&FIREFLY).unwrap_or_default();
    window.title = format!(
        "firefly_meadow: {} fireflies, {} landings (swarms {:?})",
        c.alive, landed.total, landed.by_swarm
    );
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut grass: ResMut<Assets<MeadowGrass>>,
    mut types: ResMut<ParticleTypes>,
    mut flies: ResMut<Assets<Fireflies>>,
    mut std_mat: ResMut<Assets<StdParticleMaterial>>,
) {
    let all = gpu.buffer_uninit::<Blade>(u64::from(N));
    let visible = gpu.buffer_uninit::<Blade>(u64::from(CAP * SLOTS));
    let counts = gpu.buffer(vec![0u32; SLOTS as usize]);
    let stats = gpu.buffer(vec![0u32; STATS]);
    commands.spawn((
        SeedMeadow { all: all.clone(), region: REGION },
        Dispatch::per_element(&all),
        RunOnce,
    ));
    commands.spawn((
        ResetMeadow { counts: counts.clone(), stats: stats.clone() },
        Dispatch::per_element(&stats),
        GpuStage::FrameStart,
    ));
    commands.spawn((
        CullMeadow {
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
    commands.spawn(CpuMirror::new(&counts));
    commands.spawn(CpuMirror::new(&stats));
    let material = grass.add(MeadowGrass {
        base: LinearRgba::rgb(0.008, 0.022, 0.022),
        tip: LinearRgba::rgb(0.06, 0.14, 0.12),
        glow: LinearRgba::rgb(0.55, 1.0, 0.3),
        blades: visible.clone(),
    });
    commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        GpuInstances::per_view(&visible, &counts, CAP),
        InstancedMaterial::new(material),
        bevy::light::NotShadowCaster,
    ));
    commands.insert_resource(Bufs { stats });

    // The fireflies: one type, three instances (three tints) and one neighbours grid.
    let sprite = std_mat.add(
        StdParticleMaterial::default()
            .with_blend(Blend::Additive)
            .with_lighting(ParticleLighting::Lit {
                ambient: LinearRgba::gray(0.6),
                light: 0.8,
                wrap: 0.4,
                normal: ParticleNormal::Spherical,
            })
            .with_emissive_scale(5.0),
    );
    let module = flies.add(Fireflies {
        radius: 1.6,
        separation: 3.0,
        alignment: 0.9,
        cohesion: 0.22,
        min_speed: 0.45,
        max_speed: 1.9,
        spread: 7.0,
        center: Vec3::new(0.0, 0.0, -12.0),
        radius_limit: 20.0,
        dive_chance: 0.006,
    });
    types
        .define(
            &FIREFLY,
            Emitter::new(module)
                .capacity(1536)
                .budget(1536 * 3)
                .spawn(Spawn::burst(PER_SWARM))
                // A firefly that touches the ground stops dead (and the hook starts its rest).
                .collision(ParticleCollision {
                    radius: 0.02,
                    event_speed: 0.4,
                    ..ParticleCollision::sticking()
                })
                .collide([Collide::Colliders])
                .render(ParticleRender::billboard(sprite))
                .with_stats(),
        )
        .expect("the firefly module is registered");
    for (origin, tint) in SWARMS {
        commands.spawn((
            ParticleEmitter::of(&FIREFLY).with_params([tint, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
            Transform::from_translation(origin),
        ));
    }
    // The ground catches the fireflies that dive.
    commands.spawn((ParticleCollider::plane().with_tag(1), Transform::from_xyz(0.0, 0.0, 0.0)));
    // The cursor's attractor.
    commands.spawn((
        Attractor,
        ForceField::attractor(7.0).within(16.0).falloff(Falloff::Smooth),
        Transform::from_translation(attractor_path(0.0)),
    ));
}

#[allow(clippy::too_many_arguments)]
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut std: ResMut<Assets<StandardMaterial>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    let sky = look::SkyDome::night();
    let moon = sky.sun.truncate().normalize();
    look::spawn_sky(&mut commands, &mut meshes, &mut skies, sky);

    // The ground under the grass.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(400.0, 400.0))),
        MeshMaterial3d(std.add(StandardMaterial {
            base_color: Color::srgb(0.015, 0.03, 0.03),
            perceptual_roughness: 1.0,
            ..default()
        })),
    ));
    // Trees and a ring of hills against the sky.
    let dark = std.add(StandardMaterial {
        base_color: Color::srgb(0.012, 0.02, 0.022),
        perceptual_roughness: 0.95,
        ..default()
    });
    let trunk = meshes.add(Cylinder::new(0.22, 1.0));
    let crown = meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap());
    for (i, (x, z, h)) in [
        (-14.0, -30.0, 8.0),
        (-24.0, -18.0, 9.5),
        (17.0, -26.0, 7.5),
        (24.0, -6.0, 9.0),
        (-6.0, -44.0, 11.0),
        (8.0, -48.0, 10.0),
        (30.0, -34.0, 12.0),
        (-30.0, -40.0, 10.5),
    ]
    .into_iter()
    .enumerate()
    {
        let turn = Quat::from_rotation_y(i as f32 * 1.7);
        commands.spawn((
            Mesh3d(trunk.clone()),
            MeshMaterial3d(dark.clone()),
            Transform::from_xyz(x, h * 0.3, z).with_scale(Vec3::new(1.0, h * 0.6, 1.0)),
        ));
        for (off, r) in [
            (Vec3::new(0.0, 0.0, 0.0), 0.34),
            (Vec3::new(0.3, -0.05, 0.1), 0.26),
            (Vec3::new(-0.28, 0.0, -0.1), 0.27),
            (Vec3::new(0.05, 0.28, 0.05), 0.22),
        ] {
            commands.spawn((
                Mesh3d(crown.clone()),
                MeshMaterial3d(dark.clone()),
                Transform::from_translation(Vec3::new(x, h * 0.78, z) + turn * off * h)
                    .with_scale(Vec3::new(r * h * 1.2, r * h, r * h * 1.2)),
            ));
        }
    }
    for k in 0..40 {
        let a = TAU * (0.15 + 0.7 * k as f32 / 40.0);
        let r = 85.0 + 8.0 * ((k * 7) % 5) as f32;
        commands.spawn((
            Mesh3d(crown.clone()),
            MeshMaterial3d(dark.clone()),
            Transform::from_xyz(r * a.cos() * 1.1, 0.0, -r * a.sin()).with_scale(Vec3::new(
                16.0,
                5.0 + ((k * 13) % 7) as f32,
                12.0,
            )),
        ));
    }
    // The cursor's orb: a small glow where the attractor is.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.06))),
        MeshMaterial3d(std.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: LinearRgba::new(2.0, 8.0, 8.0, 1.0),
            ..default()
        })),
        Transform::default(),
        OrbOfAttractor,
    ));
    // The landing lights.
    for rank in 0..8 {
        commands.spawn((
            LandingLight(rank),
            PointLight {
                intensity: 0.0,
                range: 4.5,
                color: Color::srgb(0.6, 1.0, 0.35),
                ..default()
            },
            Transform::default(),
        ));
    }
    // The moon.
    commands.spawn((
        DirectionalLight {
            illuminance: 1000.0,
            color: Color::srgb(0.55, 0.68, 1.0),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::default().looking_to(-moon, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 40.0, ..default() }.build(),
    ));
    // The camera.
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 58f32.to_radians(), ..default() }),
        camera_pose(0.0, 40.0),
        Msaa::Off,
        Hdr,
        Bloom { intensity: 0.32, ..Bloom::NATURAL },
        DistanceFog {
            color: Color::srgb(0.012, 0.024, 0.045),
            directional_light_color: Color::srgb(0.5, 0.65, 1.0),
            directional_light_exponent: 20.0,
            falloff: FogFalloff::Exponential { density: 0.017 },
        },
    ));
}

/// A blade of grass: a tapering strip with its tip pinched (the same as the `grass` example's).
fn blade_mesh() -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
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

// ---------------------------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------------------------

const NEAR_RADIUS: f32 = 6.0;
/// Frames the script reads the fireflies back at: before the attractor moves, and after.
const READ_BEFORE: u32 = 155;
const READ_AFTER: u32 = 400;
const READ_SEEN: u32 = 250;
const GPU_BUDGET_MS: f64 = 4.0;

#[derive(Resource, Default)]
struct Script {
    frame: u32,
    /// Fireflies within `NEAR_RADIUS` of `SPOT_B`, and alive, before and after the attractor moved there.
    near: [Option<(u32, u32)>; 2],
    /// Highest and mean altitude of the fireflies at the second read.
    altitude: Option<(f32, f32)>,
    /// Mean neighbours seen by the flying fireflies, and how many were flying.
    seen: Option<(f32, u32)>,
    stats_update: u64,
    /// (frame, level of the brightest recent landing) as the CPU set it each frame.
    levels: std::collections::VecDeque<(u32, f32)>,
    max_lit: u32,
    quiet_lit: u32,
    quiet_reads: u32,
    gpu_ms: Vec<f64>,
}

#[allow(clippy::too_many_arguments)]
fn script(
    mut commands: Commands,
    mode: Res<Mode>,
    mut s: ResMut<Script>,
    meadow: Res<Meadow>,
    frame: Res<FrameCount>,
    types: Res<ParticleTypes>,
    bufs: Res<Bufs>,
    mirrors: Query<&CpuMirror<u32>>,
    timings: Res<PrismTimings>,
) {
    s.frame += 1;
    // The brightest landing level this frame's render will see.
    let level = meadow.glows.iter().map(|g| g.w).fold(0.0, f32::max);
    s.levels.push_back((frame.0, level));
    if s.levels.len() > 600 {
        s.levels.pop_front();
    }
    if *mode != Mode::Check {
        return;
    }
    if s.frame > 100 && timings.supported == Some(true) && s.gpu_ms.len() < 150 {
        s.gpu_ms.push(timings.total_ms());
    }
    // Lit blades, from the kernel's counter, against the recent landings' level at the same frame.
    let mirror = |b: &GpuBuffer<u32>| mirrors.iter().find(|m| m.buffer() == b);
    if let Some(stats_m) = mirror(&bufs.stats)
        && let Some(stats) = stats_m.latest().map(<[u32]>::to_vec)
        && stats_m.updates() != s.stats_update
    {
        s.stats_update = stats_m.updates();
        let tagged = stats_m.frame();
        if tagged >= 60
            && let Some(&(_, lvl)) = s.levels.iter().find(|(f, _)| *f == tagged)
        {
            let lit = stats[2];
            if MUTED_READS.contains(&tagged) {
                // The grass was told nothing: no blade may glow.
                s.quiet_reads += 1;
                s.quiet_lit = s.quiet_lit.max(lit);
            } else if tagged > MUTE.end + 20 {
                s.max_lit = s.max_lit.max(lit);
            }
            let _ = lvl;
        }
    }
    // Reading the fireflies back: where they are (the attractor), how many neighbours they see.
    if let Some(buffers) = types.buffers(&FIREFLY) {
        for (at, which) in [(READ_BEFORE, 0usize), (READ_AFTER, 1usize)] {
            if s.frame == at {
                commands.readback(buffers.particles()).once().observe(
                    move |ev: On<GpuRead<ParticleCore>>, mut s: ResMut<Script>| {
                        let (mut near, mut alive) = (0, 0);
                        let (mut top, mut sum) = (f32::MIN, 0.0);
                        for p in ev.data().iter().filter(|p| p.life > 0.0) {
                            alive += 1;
                            near += u32::from(p.pos.distance(SPOT_B) < NEAR_RADIUS);
                            top = top.max(p.pos.y);
                            sum += p.pos.y;
                        }
                        s.near[which] = Some((near, alive));
                        s.altitude = Some((top, sum / alive.max(1) as f32));
                    },
                );
            }
        }
        if s.frame == READ_SEEN {
            commands.readback(&buffers.looks_as::<Fly>()).once().observe(
                |ev: On<GpuRead<FlyCold>>, mut s: ResMut<Script>| {
                    // The live ones (an empty slot has no color) that are flying (a resting one sees nothing).
                    let seen: Vec<f32> = ev
                        .data()
                        .iter()
                        .filter(|c| c.color.w > 0.0 && c.rest <= 0.0)
                        .map(|c| c.seen)
                        .collect();
                    let n = seen.len() as u32;
                    s.seen = Some((seen.iter().sum::<f32>() / seen.len().max(1) as f32, n));
                },
            );
        }
    }
}

fn verify(
    mode: Res<Mode>,
    s: Res<Script>,
    landed: Res<Landings>,
    types: Res<ParticleTypes>,
    timings: Res<PrismTimings>,
    mut check: ResMut<ExampleCheck>,
) {
    if *mode != Mode::Check || s.frame < READ_AFTER + 30 {
        return;
    }
    let (Some((nb, alive_b)), Some((na, alive_a))) = (s.near[0], s.near[1]) else { return };
    let Some((seen, flying)) = s.seen else { return };
    let events = types.event_stats(&FIREFLY).unwrap_or_default();
    let c = types.counters(&FIREFLY).unwrap_or_default();
    // 1. Neighbours: the flying ones see several on average.
    let neighbours_ok = alive_b == 3 * PER_SWARM && flying > 2000 && seen > 2.0;
    // 2. The cursor: the attractor moved to SPOT_B, and fireflies gathered there.
    let cursor_ok = na > 2 * nb + 40;
    // 3. Events: every landing the GPU wrote was delivered to Bevy, none lost, from every swarm.
    let events_ok = landed.total > 40
        && u64::from(landed.total) == events.delivered
        && events.lost == 0
        && landed.by_swarm.iter().all(|n| *n > 5);
    // 4. The grass: blades glow after landings, and none while the check keeps the grass uninformed.
    let grass_ok = s.max_lit > 300 && s.quiet_reads > 30 && s.quiet_lit == 0;
    // 5. Timing.
    let (timing_ok, timing) = if timings.supported == Some(true) && !s.gpu_ms.is_empty() {
        let ms = s.gpu_ms.iter().sum::<f64>() / s.gpu_ms.len() as f64;
        (ms < GPU_BUDGET_MS, format!("{ms:.2} ms GPU per frame (budget {GPU_BUDGET_MS} ms)"))
    } else {
        (true, "GPU timestamps unsupported on this device: timing not checked".to_string())
    };
    check.set(
        neighbours_ok && cursor_ok && events_ok && grass_ok && timing_ok,
        format!(
            "{alive_b} fireflies in 3 swarms (altitude: highest {:.1} m, mean {:.1} m), the {flying} flying ones see {seen:.1} neighbours on average; cursor: \
             {nb} of {alive_b} within {NEAR_RADIUS} m of the spot before the attractor moved there, {na} of {alive_a} \
             after; landings {} (swarms {:?}), typed events delivered {} of {} written, lost {}; grass: at most {} \
             blades glowing, {} of them while the landings were muted (over {} readbacks: must be 0); {} alive by the \
             counters; {timing}",
            s.altitude.map_or(0.0, |a| a.0),
            s.altitude.map_or(0.0, |a| a.1),
            landed.total,
            landed.by_swarm,
            events.delivered,
            events.written,
            events.lost,
            s.max_lit,
            s.quiet_lit,
            s.quiet_reads,
            c.alive
        ),
    );
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example.
fn record_preset() -> RecordPreset {
    RecordPreset::new(LOOP)
        .warmup(6.0)
        .xfade(1.5)
        .poster(0.4)
        .out_fps(30)
        .camera(|t, period, tf, _| *tf = camera_pose(t, period))
}
