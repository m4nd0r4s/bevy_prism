//! `storm_coast` (showcase, prism-cdw.3): a lighthouse at dusk in a storm. One `Wind` global drives
//! everything that moves. Original and procedural, all of it: nothing here is an asset but the WESL.
//!
//! - **The sea** (`assets/materials/storm_sea.wesl`): a `SurfaceMaterial` with five swells in
//!   `vertex()` (peaky crests, an analytic normal) whose direction and height follow `Wind`, foam on the
//!   crests and, from the prepass depth, in the shallows at the foot of the cliffs, a fake sky
//!   reflection by Fresnel and a teal glow in the thin crests.
//! - **The cliffs** (`assets/materials/coast_terrain.wesl`): one heightfield (a cove between a plateau, a
//!   promontory and a headland) as a mesh, shaded from the world position (layered, wet rock; peaty
//!   ground) and mirrored by the kernel that seeds the grass.
//! - **The grass**: 1M blades seeded once on the plateau, culled per view by a kernel that reads `Wind`
//!   and gives each blade its gust (noise advected downwind), drawn instanced by a material that bends
//!   them with the same `Wind`. `GpuInstances::per_view` + `InstancedMaterial`, as in `grass`.
//! - **The wind**: `Wind` is a `MaterialGlobals` resource the CPU writes once a frame (a base that
//!   breathes, two gusts per loop). The culling kernel, the grass material and the sea material read it as a
//!   global; a `ForceField::wind` entity is set from it, so the rain bends with the grass; a second,
//!   local gust field runs downwind through the scene.
//! - **The rain** (`assets/vfx/storm_rain.wesl`): 28 000 drops a second in a box that follows the camera,
//!   killed by analytic colliders (the sea, the land, the lighthouse, a slab of rock); every drop that hits
//!   spawns one droplet through `Spawn::on_collision_of("rain", 1)` and, for one in eight, a typed
//!   event that reaches Bevy as a `ParticleEvent<StormHit>`.
//! - **The lightning** (`assets/vfx/storm_lightning.vfx.ron`): a `Vfx` with a ribbon emitter (the bolt:
//!   a jagged channel and two forks, flickering through three return strokes), a `Light` track (a point
//!   light in the cloud), a `PostPulse` track (the camera's `LightningFlash` post effect: a cold lift and
//!   a glare), a `CameraShake` and an `Event`. The sky's clouds light up with it.
//! - **The lighthouse** (`assets/materials/beam.wesl`): two arms of beam as long cones drawn additive and
//!   unlit (bright where seen through their middle, fading at their silhouette and along their length,
//!   with streaks of rain flying through), plus a `SpotLight` on each; the lantern's glass is HDR, so the
//!   bloom takes it. Under `PRISM_RECORD` the beam turns half a turn per loop and the strikes fall at fixed
//!   seconds of it (`RecordClock`).
//!
//! Check (`PRISM_EXIT_AFTER=600`, fixed 1/60 s step), by counters, by reading things back and by captures:
//! 1. **rain splashes**: the rain's collision counter is large and the splash type spawned one droplet per
//!    collision (within the readback skew), and typed events reached Bevy from the sea, the land and the
//!    lighthouse;
//! 2. **one wind moves the grass and the rain together**: in a calm and in a gust (the script drives `Wind`)
//!    the culling kernel echoes exactly the strength the CPU set, the mean sway of the visible blades
//!    rises with it, and the rain's mean velocity along the wind rises with it;
//! 3. **lightning raises the brightness, then it decays**: the mean luminance of the frame just before the
//!    strike, at its peak and 80 frames later, and the `LightningStrike` event arrived;
//! 4. **timing**: the GPU time of a frame (the kernels, the particles, the draws) stays under a budget.
//!
//! `PRISM_STORM_FREE=1` with `PRISM_EXIT_AFTER=N` and `PRISM_SCREENSHOT=file.png` takes a picture of the
//! free-running storm (its own wind and strikes, on the scene clock) instead of running the check.
//!
//!   cargo run --release -p bevy_prism --example storm_coast
//!   PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example storm_coast   # exits and prints PASS
//!   scripts/record.sh storm_coast
use std::f32::consts::{PI, TAU};
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::diagnostic::FrameCount;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordClock,
    RecordPreset, fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::types::ParticleCore;
use bevy_prism::particles::{Collide, ParticleEvent, Spawn};
use bevy_prism::prelude::*;

#[path = "support/coast.rs"]
mod coast;
#[path = "support/look.rs"]
mod look;

static RAIN: EmitterType = EmitterType::new("rain");
static SPLASH: EmitterType = EmitterType::new("splash");

/// Blades: a jittered 1000x1000 grid over `REGION`.
const GRID: u32 = 1000;
const N: u32 = GRID * GRID;
/// The region the blades are seeded in: `(x0, z0, x1, z1)`.
const REGION: Vec4 = Vec4::new(-46.0, -38.0, 46.0, 42.0);
/// Blades reserved in the view's compacted list.
const CAP: u32 = 420_000;
/// Views the list is laid out for: the camera and the sun's four cascades (which do not draw it).
const SLOTS: u32 = 5;
/// `stats`: wind echo, overflow, sum of the sway x 1000, count.
const STATS: usize = 4;

/// The loop of the recording (s) and the shape of the storm inside it.
const LOOP: f32 = 10.0;
const FRAME: f32 = 1.0 / 60.0;

#[gpu_type(module = "coast::types", auto_pad)]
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

/// The wind, one resource for the whole scene: the culling kernel, the grass, the sea (and, through a
/// `ForceField` set from it every frame, the rain) all follow it. `dir` is a unit vector on the ground
/// plane (x, z), `strength` runs from about 0.1 (calm) to 1.5 (a gust), `time` is the scene clock.
#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Wind {
    dir: Vec2,
    strength: f32,
    time: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/storm_coast/seed.wesl")]
struct SeedCoast {
    #[storage(write)]
    all: GpuBuffer<Blade>,
    #[param]
    region: Vec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/storm_coast/reset.wesl")]
struct ResetCoast {
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/storm_coast/cull.wesl", globals(Wind))]
struct CullCoast {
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
    shader = "materials/storm_grass.wesl",
    cull = None,
    double_sided = true,
    shadows = false,
    features(subsurface),
    globals(Wind)
)]
struct CoastGrass {
    #[param]
    base: LinearRgba,
    #[param]
    tip: LinearRgba,
    #[param]
    dry: LinearRgba,
    /// The list compacted by the culling (the same buffer as `GpuInstances`).
    #[storage(read)]
    blades: GpuBuffer<Blade>,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/storm_sea.wesl",
    prepass = false,
    shadows = false,
    render_method = Forward,
    globals(Wind)
)]
struct StormSea {
    #[param]
    deep: LinearRgba,
    #[param]
    shallow: LinearRgba,
    #[param]
    foam: LinearRgba,
    /// The sky's horizon color, for the reflection.
    #[param]
    horizon: LinearRgba,
    #[param]
    zenith: LinearRgba,
    /// `x` wave height scale, `y` shortest wavelength drawn (m), `z` ripple strength, `w` shore foam.
    #[param]
    waves: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/coast_terrain.wesl")]
struct CoastTerrain {
    #[param]
    grass: LinearRgba,
    #[param]
    rock: LinearRgba,
    /// How wet the dry ground is (the rain), 0..1.
    #[param]
    wet: f32,
}

/// One arm of the lighthouse's beam.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/beam.wesl",
    model = Unlit,
    blend = Additive,
    prepass = false,
    shadows = false,
    depth_write = false,
    cull = None
)]
struct Beam {
    /// The lantern (`xyz`) and the cone's length (`w`).
    #[param]
    origin: Vec4,
    /// The direction (`xyz`, unit) and the radius at the far end (`w`).
    #[param]
    axis: Vec4,
    #[param]
    color: LinearRgba,
    /// `x` intensity, `y` power of the middle's brightness, `z` soft depth, `w` streaks.
    #[param]
    shape: Vec4,
}

/// The post flash of a strike (`assets/post/lightning_flash.wesl`), pulsed by the Vfx's `PostPulse` track.
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/lightning_flash.wesl", stage = BeforeTonemap)]
struct LightningFlash {
    /// Screen position of the bolt (`xy`, 0..1).
    #[param]
    center: Vec4,
    #[param]
    color: LinearRgba,
    #[param]
    glow: f32,
    #[param]
    gain: f32,
    #[param]
    lift: f32,
    #[weight]
    strength: f32,
}

/// The ribbons of a bolt: the standard fields plus the ribbon roles.
#[derive(ParticleLayout, Clone, Copy)]
struct BoltPoint {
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
    #[particle(ribbon_id)]
    trail: u32,
    #[particle(ribbon_order)]
    seq: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(layout = BoltPoint, shader = "vfx/storm_bolt.wesl", capacity = 256)]
struct Bolt {
    #[param]
    width: f32,
    #[param]
    wander: f32,
}

/// What the rain's hook sends to the CPU for one drop in eight that hits something.
#[gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct StormHit {
    /// Speed along the surface's normal (m/s).
    speed: f32,
    /// The collider's tag: what it is (`TAG_*`).
    tag: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    name = "storm_rain",
    shader = "vfx/storm_rain.wesl",
    capacity = 196_608,
    collide = Colliders,
    fields,
    on_collide,
    events(StormHit, capacity = 4096)
)]
struct Rain {
    #[param]
    half_x: f32,
    #[param]
    half_z: f32,
    #[param]
    top: f32,
    #[param]
    fall: f32,
    #[param]
    width: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(name = "storm_splash", shader = "vfx/storm_splash.wesl", capacity = 65_536)]
struct Splash {
    #[param]
    speed: f32,
    #[param]
    size: f32,
}

const TAG_SEA: u32 = 1;
const TAG_LAND: u32 = 2;
const TAG_SLAB: u32 = 3;
const TAG_TOWER: u32 = 4;
const TAG_DOME: u32 = 5;

/// How the example runs: free (the storm repeats every `LOOP` seconds of the scene clock), recording
/// (the strikes and the beam are keyed to `RecordClock`) or under the check.
#[derive(Resource, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Free,
    Record,
    Check,
}

/// A scheduled strike: when (s into the loop), where it lands, the vector from the cloud down, its
/// power (the light's peak, relative).
struct Strike {
    at: f32,
    target: Vec3,
    down: Vec3,
    power: f32,
    seed: f32,
}

const STRIKES: [Strike; 2] = [
    Strike {
        at: 3.2,
        target: Vec3::new(-14.0, 0.5, -95.0),
        down: Vec3::new(5.0, -96.0, -8.0),
        power: 1.0,
        seed: 3.0,
    },
    Strike {
        at: 7.0,
        target: Vec3::new(52.0, 0.5, -120.0),
        down: Vec3::new(-6.0, -100.0, 4.0),
        power: 0.7,
        seed: 8.0,
    },
];

/// The strike the check fires (frame `STRIKE_FRAME`): the first of the loop's.
const STRIKE_FRAME: u32 = 330;

#[derive(Resource, Default)]
struct Storm {
    /// The scene clock (s), advanced by `Time` (a fixed step under the check and the recording).
    clock: f32,
    /// This frame's loop phase and the last one (to see which strikes it crossed).
    phase: f32,
    last_phase: Option<f32>,
    /// The last strike: when (scene clock) and its power.
    last_strike: Option<(f32, f32)>,
    /// Thunder heard (`VfxEvent`s).
    thunder: u32,
    strikes: u32,
}

/// The effects the example plays.
#[derive(Resource)]
struct Effects {
    lightning: Handle<Vfx>,
}

/// The rain's player, which follows the camera.
#[derive(Resource)]
struct Rainfall(Entity);

/// The wind's force fields: the global one and the local gust.
#[derive(Component)]
struct GlobalWind;
#[derive(Component)]
struct GustFront;

/// One arm of the beam: its angle offset (0 or pi) and, for the cone, its material.
#[derive(Component)]
struct BeamArm {
    offset: f32,
    material: Option<Handle<Beam>>,
}

#[derive(Resource)]
struct Lantern {
    pos: Vec3,
}

/// The sky's handle (the flash is written into it every frame).
#[derive(Resource)]
struct SkyHandle(Handle<look::SkyDome>);

/// What the "audio" heard: drops per surface, from the typed events.
#[derive(Resource, Default)]
struct Mixer {
    by_tag: [u32; 6],
    total: u32,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_STORM_FREE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — storm_coast".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_surface_material::<CoastGrass>()
    .add_surface_material::<StormSea>()
    .add_surface_material::<CoastTerrain>()
    .add_surface_material::<Beam>()
    .add_surface_material::<look::SkyDome>()
    .add_kernel::<SeedCoast>()
    .add_kernel::<ResetCoast>()
    .add_kernel::<CullCoast>()
    .add_post_process_material::<LightningFlash>()
    .add_vfx_module::<Rain>()
    .add_vfx_module::<Splash>()
    .add_vfx_module_data::<Bolt>()
    .insert_resource(mode)
    .insert_resource(ClearColor(Color::srgb(0.03, 0.04, 0.05)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.55, 0.66, 0.9),
        brightness: 150.0,
        ..default()
    })
    .insert_resource(PrismTimingSettings { enabled: mode == Mode::Check, diagnostics: false })
    .init_resource::<Wind>()
    .init_resource::<Storm>()
    .init_resource::<Mixer>()
    .init_resource::<Script>()
    .add_systems(Startup, (setup, scene, lighthouse))
    .add_systems(
        Update,
        (
            clock_and_wind,
            strikes,
            turn_the_beam,
            fly,
            follow_camera,
            look::sky_follow,
            hear,
            hud,
            script,
            verify,
        )
            .chain(),
    )
    .insert_resource(record_preset());
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The camera, the wind and the storm's schedule
// ---------------------------------------------------------------------------------------------

/// The camera at time `t` of a loop of `period`: a slow drift on the plateau, looking out over the cove
/// at the headland and its lighthouse. Periodic in `period`.
fn camera_pose(t: f32, period: f32) -> Transform {
    let a = TAU * t / period.max(1e-3);
    let x = -9.0 + 4.0 * a.sin();
    let z = 17.0 - 1.5 * (1.0 - a.cos());
    // Two and a half meters over the grass, whatever the ground does there.
    let y = coast::coast_height(x, z).max(coast::PLATEAU - 0.5) + 2.6 + 0.2 * (2.0 * a).sin();
    let target = Vec3::new(10.0 + 3.0 * a.sin(), 15.0, -26.0);
    Transform::from_xyz(x, y, z).looking_at(target, Vec3::Y)
}

/// The wind's strength at `phase` seconds into the loop: a base that breathes, and two gusts.
fn wind_strength(phase: f32) -> f32 {
    let base = 0.62
        + 0.1 * (TAU * 2.0 * phase / LOOP).sin()
        + 0.06 * (TAU * 3.0 * phase / LOOP + 1.0).sin();
    let gust = |c: f32, w: f32, a: f32| a * (-((phase - c) / w).powi(2)).exp();
    (base + gust(3.4, 0.9, 0.7) + gust(7.6, 0.8, 0.5)).max(0.1)
}

/// The wind's direction at `phase`: from the left, easing around a little.
fn wind_dir(phase: f32) -> Vec2 {
    Vec2::from_angle(0.64 + 0.12 * (TAU * phase / LOOP).sin())
}

/// The loop's phase this frame (`None` in a recording that has not started saving yet).
fn loop_phase(mode: Mode, storm: &Storm, rec: &RecordClock) -> Option<f32> {
    match mode {
        Mode::Record => rec.t.map(|t| t.rem_euclid(LOOP)),
        _ => Some(storm.clock.rem_euclid(LOOP)),
    }
}

/// The check drives the wind itself: calm, then a ramp to a gust, held.
fn check_strength(frame: u32) -> f32 {
    let ramp = ((frame as f32 - 130.0) / 40.0).clamp(0.0, 1.0);
    0.15 + (1.45 - 0.15) * ramp * ramp * (3.0 - 2.0 * ramp)
}

#[allow(clippy::too_many_arguments)]
fn clock_and_wind(
    time: Res<Time>,
    mode: Res<Mode>,
    rec: Res<RecordClock>,
    frame: Res<FrameCount>,
    mut storm: ResMut<Storm>,
    mut wind: ResMut<Wind>,
    mut globals: Query<&mut ForceField, (With<GlobalWind>, Without<GustFront>)>,
    mut gusts: Query<(&mut ForceField, &mut Transform), With<GustFront>>,
    cam: Single<&GlobalTransform, With<ExampleCaptureCamera>>,
) {
    storm.clock += time.delta_secs();
    let Some(phase) = loop_phase(*mode, &storm, &rec) else { return };
    storm.phase = phase;
    let (dir, strength) = match *mode {
        Mode::Check => (wind_dir(0.0), check_strength(frame.0)),
        _ => (wind_dir(phase), wind_strength(phase)),
    };
    *wind = Wind { dir, strength, time: storm.clock };
    // The rain's wind: the same direction and strength, as a force field (m/s).
    let dir3 = Vec3::new(dir.x, 0.0, dir.y);
    for mut f in &mut globals {
        f.direction = dir3;
        f.strength = 12.5 * strength;
    }
    // A gust front runs through the scene downwind every 4.5 s: a sphere of stronger wind that sweeps
    // across the view (it is off in the check, to keep the rain's numbers clean).
    let sweep = (storm.clock / 4.5).fract();
    let along = -70.0 + 140.0 * sweep;
    let center = Vec3::new(cam.translation().x, 20.0, cam.translation().z - 25.0) + dir3 * along;
    let pulse = (PI * sweep).sin();
    for (mut f, mut t) in &mut gusts {
        f.direction = dir3;
        f.strength = if *mode == Mode::Check { 0.0 } else { 9.0 * pulse * strength };
        t.translation = center;
    }
}

/// Plays the strikes of the loop (or the check's one) when the phase crosses their time. The first
/// frames play an unlit, unseen bolt far below the sea: the first play of an effect creates its particle
/// type, and that must not happen in the middle of the first real strike.
fn strikes(
    mut commands: Commands,
    mode: Res<Mode>,
    frame: Res<FrameCount>,
    effects: Res<Effects>,
    mut storm: ResMut<Storm>,
    cam: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    mut flash: Single<&mut LightningFlash>,
) {
    let phase = storm.phase;
    let last = storm.last_phase.replace(phase);
    if frame.0 == 3 {
        commands.spawn((
            VfxPlayer::new(effects.lightning.clone())
                .despawn_when_finished()
                .with_param("bolt", Vec4::new(0.0, -10.0, 0.0, 1.0))
                .with_param("intensity", 0.0f32),
            Transform::from_xyz(0.0, -400.0, 0.0),
        ));
    }
    let mut fire: Vec<usize> = Vec::new();
    match *mode {
        Mode::Check => {
            if frame.0 == STRIKE_FRAME {
                fire.push(0);
            }
        }
        _ => {
            if let Some(last) = last {
                for (i, s) in STRIKES.iter().enumerate() {
                    // Crossed between the last frame and this one (a wrap of the loop crosses nothing).
                    if last < phase && last < s.at && phase >= s.at {
                        fire.push(i);
                    }
                }
            }
        }
    }
    for i in fire {
        let s = &STRIKES[i];
        let top = s.target - s.down;
        commands.spawn((
            VfxPlayer::new(effects.lightning.clone())
                .despawn_when_finished()
                .with_seed(7 + i as u32)
                .with_param("bolt", Vec4::new(s.down.x, s.down.y, s.down.z, s.seed))
                .with_param("intensity", 3.2e8 * s.power),
            Transform::from_translation(top),
        ));
        storm.last_strike = Some((storm.clock, s.power));
        storm.strikes += 1;
        // The glare is centered where the bolt is on the screen.
        if let Some(ndc) = cam.0.world_to_ndc(cam.1, s.target + s.down * -0.35) {
            flash.center = Vec4::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, 0.0, 0.0);
        }
    }
}

/// The sky's flash follows the strike's strokes (the same shape as the Vfx's curves).
fn sky_flash(t: f32) -> f32 {
    if t < 0.0 {
        return 0.0;
    }
    let g = |c: f32, w: f32| (-((t - c) / w).powi(2)).exp();
    g(0.02, 0.03).max(0.75 * g(0.15, 0.04)).max(0.5 * g(0.27, 0.05)) + 0.15 * (-t * 5.0).exp()
}

/// Turns the beam: half a turn per loop (two arms: the picture repeats), keyed to the recording's clock.
#[allow(clippy::too_many_arguments)]
fn turn_the_beam(
    mode: Res<Mode>,
    storm: Res<Storm>,
    rec: Res<RecordClock>,
    lantern: Res<Lantern>,
    sky: Res<SkyHandle>,
    mut skies: ResMut<Assets<look::SkyDome>>,
    mut beams: ResMut<Assets<Beam>>,
    mut arms: Query<(&BeamArm, &mut Transform, Has<Mesh3d>)>,
) {
    // The flash on the clouds.
    if let Some(mut sky_mat) = skies.get_mut(&sky.0) {
        sky_mat.extra.y =
            storm.last_strike.map_or(0.0, |(t0, power)| power * sky_flash(storm.clock - t0));
    }
    let t = match *mode {
        Mode::Record => rec.t.unwrap_or(0.0),
        _ => storm.clock,
    };
    let angle = 0.35 + PI * t / LOOP;
    const LENGTH: f32 = 190.0;
    for (arm, mut tf, is_cone) in &mut arms {
        let a = angle + arm.offset;
        let d = Vec3::new(a.cos(), 0.05, a.sin()).normalize();
        if is_cone {
            tf.translation = lantern.pos + d * LENGTH * 0.5;
            tf.rotation = Quat::from_rotation_arc(Vec3::Y, -d);
            if let Some(mut m) = arm.material.as_ref().and_then(|h| beams.get_mut(h)) {
                m.origin = lantern.pos.extend(LENGTH);
                m.axis = d.extend(m.axis.w);
            }
        } else {
            // The spotlight looks along the beam.
            tf.translation = lantern.pos;
            tf.look_to(d, Vec3::Y);
        }
    }
}

/// Without a recording, the camera follows its path on the scene clock (a recording's preset drives it).
fn fly(
    storm: Res<Storm>,
    mode: Res<Mode>,
    mut cam: Single<&mut Transform, With<ExampleCaptureCamera>>,
) {
    if *mode != Mode::Record {
        **cam = camera_pose(storm.clock, 40.0);
    }
}

/// The rain's box follows the camera, 28 m ahead of it.
fn follow_camera(
    rain: Res<Rainfall>,
    cam: Single<&GlobalTransform, With<ExampleCaptureCamera>>,
    mut players: Query<&mut Transform, Without<ExampleCaptureCamera>>,
) {
    let fwd = cam.forward().as_vec3();
    let ahead = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * 28.0;
    if let Ok(mut t) = players.get_mut(rain.0) {
        t.translation = Vec3::new(cam.translation().x, 0.0, cam.translation().z) + ahead;
    }
}

fn hear(
    frame: Res<FrameCount>,
    mut hits: MessageReader<ParticleEvent<StormHit>>,
    mut thunder: MessageReader<VfxEvent>,
    mut mixer: ResMut<Mixer>,
    mut storm: ResMut<Storm>,
) {
    for e in hits.read() {
        mixer.total += 1;
        mixer.by_tag[(e.payload.tag as usize).min(5)] += 1;
    }
    // (The unseen bolt of the first frames, which warms the effect up, is not a strike.)
    let heard = thunder.read().filter(|e| e.name == "LightningStrike").count() as u32;
    if frame.0 > 60 {
        storm.thunder += heard;
    }
}

fn hud(
    wind: Res<Wind>,
    mixer: Res<Mixer>,
    types: Res<ParticleTypes>,
    mut window: Single<&mut Window, With<bevy::window::PrimaryWindow>>,
    mut n: Local<u32>,
) {
    *n += 1;
    if !(*n).is_multiple_of(15) {
        return;
    }
    let c = types.counters(&RAIN).unwrap_or_default();
    window.title = format!(
        "storm_coast: wind {:.2}, {} drops hit, heard sea {} land {} tower {}",
        wind.strength, c.collisions, mixer.by_tag[1], mixer.by_tag[2], mixer.by_tag[4]
    );
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

#[derive(Resource)]
struct Bufs {
    counts: GpuBuffer<u32>,
    stats: GpuBuffer<u32>,
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut grass: ResMut<Assets<CoastGrass>>,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut rains: ResMut<Assets<Rain>>,
    mut splashes: ResMut<Assets<Splash>>,
    mut std_mat: ResMut<Assets<StdParticleMaterial>>,
    server: Res<AssetServer>,
) {
    // The grass: seed once, reset and cull every frame, draw the view's list.
    let all = gpu.buffer_uninit::<Blade>(u64::from(N));
    let visible = gpu.buffer_uninit::<Blade>(u64::from(CAP * SLOTS));
    let counts = gpu.buffer(vec![0u32; SLOTS as usize]);
    let stats = gpu.buffer(vec![0u32; STATS]);
    commands.spawn((
        SeedCoast { all: all.clone(), region: REGION },
        Dispatch::per_element(&all),
        RunOnce,
    ));
    commands.spawn((
        ResetCoast { counts: counts.clone(), stats: stats.clone() },
        Dispatch::per_element(&stats),
        GpuStage::FrameStart,
    ));
    commands.spawn((
        CullCoast {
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
    let material = grass.add(CoastGrass {
        base: LinearRgba::rgb(0.006, 0.02, 0.012),
        tip: LinearRgba::rgb(0.07, 0.14, 0.06),
        dry: LinearRgba::rgb(0.16, 0.13, 0.06),
        blades: visible.clone(),
    });
    commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        GpuInstances::per_view(&visible, &counts, CAP),
        InstancedMaterial::new(material),
        // One list, for the camera: the sun's cascades would each ask for a slot of their own.
        bevy::light::NotShadowCaster,
    ));
    commands.insert_resource(Bufs { counts, stats });

    // The rain and its splashes, in one player that follows the camera.
    let rain_material = std_mat
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(1.15));
    let splash_material = std_mat
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(1.4));
    types
        .define(
            &RAIN,
            Emitter::new(rains.add(Rain {
                half_x: 46.0,
                half_z: 40.0,
                top: 56.0,
                fall: 14.0,
                width: 0.007,
            }))
            .capacity(196_608)
            .budget(196_608)
            .spawn(Spawn::rate(28_000.0))
            .max_lifetime(8.0)
            // Drops die on the first thing they hit; slower contacts are not events.
            .collision(ParticleCollision { kill: true, event_speed: 2.0, ..default() })
            .collide([Collide::Colliders])
            .render(ParticleRender::stretched(
                rain_material,
                Stretch { velocity_scale: 0.035, min_length: 0.0, max_length: 0.75 },
            ))
            .with_stats(),
        )
        .expect("the rain module is registered");
    types
        .define(
            &SPLASH,
            Emitter::new(splashes.add(Splash { speed: 3.2, size: 0.032 }))
                .capacity(65_536)
                .budget(65_536)
                // One droplet where each drop hit, in the same frame, along the surface normal.
                .spawn(Spawn::on_collision_of("rain", 1))
                .max_lifetime(0.5)
                .render(ParticleRender::billboard(splash_material))
                .with_stats(),
        )
        .expect("the splash module is registered");
    let player = commands
        .spawn((
            VfxPlayer::new(
                sets.add(EmitterSet::new().emitter_of("rain", RAIN).emitter_of("splash", SPLASH)),
            )
            .looping()
            .with_prewarm(4.0),
            Transform::default(),
        ))
        .id();
    commands.insert_resource(Rainfall(player));
    // The wind as force fields: the whole scene's, and a local gust that runs through it.
    commands.spawn((ForceField::wind(Vec3::X, 0.0).coupling(1.5), GlobalWind));
    commands.spawn((
        ForceField::wind(Vec3::X, 0.0).within(32.0).falloff(Falloff::Smooth).coupling(2.2),
        GustFront,
        Transform::default(),
    ));
    commands.insert_resource(Effects { lightning: server.load("vfx/storm_lightning.vfx.ron") });
}

#[allow(clippy::too_many_arguments)]
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut std: ResMut<Assets<StandardMaterial>>,
    mut terrains: ResMut<Assets<CoastTerrain>>,
    mut seas: ResMut<Assets<StormSea>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    let sky = look::SkyDome::storm_dusk();
    let horizon = sky.horizon;
    let zenith = sky.zenith;
    let sun = sky.sun.truncate().normalize();
    let (_, sky_handle) = look::spawn_sky(&mut commands, &mut meshes, &mut skies, sky);
    commands.insert_resource(SkyHandle(sky_handle));

    // The terrain.
    let terrain = terrains.add(CoastTerrain {
        grass: LinearRgba::rgb(0.02, 0.05, 0.03),
        rock: LinearRgba::rgb(0.07, 0.07, 0.075),
        wet: 0.7,
    });
    commands.spawn((
        Mesh3d(meshes.add(coast::terrain_mesh(-100.0, 80.0, -50.0, 50.0, 0.6))),
        MeshMaterial3d(terrain),
    ));

    // Boulders at the foot of the cliffs.
    let rock_mat = std.add(StandardMaterial {
        base_color: Color::srgb(0.05, 0.052, 0.058),
        perceptual_roughness: 0.4,
        reflectance: 0.4,
        ..default()
    });
    let rock_meshes: Vec<Handle<Mesh>> =
        (0..6).map(|i| meshes.add(coast::rock_mesh(11 + i))).collect();
    for (pos, size, seed) in coast::boulders(70) {
        commands.spawn((
            Mesh3d(rock_meshes[seed as usize % rock_meshes.len()].clone()),
            MeshMaterial3d(rock_mat.clone()),
            Transform::from_translation(pos)
                .with_rotation(Quat::from_rotation_y(seed as f32 * 2.3))
                .with_scale(Vec3::new(size * 1.3, size * 0.8, size)),
        ));
    }

    // Islands on the horizon, dark against the sun's glow.
    let island = std.add(StandardMaterial {
        base_color: Color::srgb(0.03, 0.032, 0.04),
        perceptual_roughness: 0.9,
        ..default()
    });
    for (x, z, sx, sy, sz, seed) in [
        (-210.0, -300.0, 75.0, 20.0, 40.0, 3u32),
        (-130.0, -350.0, 55.0, 11.0, 30.0, 5),
        (-290.0, -270.0, 55.0, 14.0, 36.0, 9),
        (170.0, -340.0, 95.0, 16.0, 45.0, 7),
        (60.0, -380.0, 40.0, 8.0, 24.0, 4),
    ] {
        commands.spawn((
            Mesh3d(meshes.add(coast::rock_mesh(40 + seed))),
            MeshMaterial3d(island.clone()),
            Transform::from_xyz(x, -2.0, z).with_scale(Vec3::new(sx, sy, sz)),
            bevy::light::NotShadowCaster,
        ));
    }

    // The sea: a fine grid around the view, and a flat far one under the horizon.
    let sea = |waves: Vec4, deep: LinearRgba, shallow: LinearRgba| StormSea {
        deep,
        shallow,
        foam: LinearRgba::rgb(0.75, 0.82, 0.88),
        horizon,
        zenith,
        waves,
    };
    let near = seas.add(sea(
        Vec4::new(1.0, 0.0, 1.0, 1.0),
        LinearRgba::rgb(0.012, 0.036, 0.046),
        LinearRgba::rgb(0.04, 0.2, 0.2),
    ));
    // The far sea is flat and takes the haze's color, so the horizon is where the sky starts.
    let far = seas.add(sea(
        Vec4::new(0.0, 1000.0, 0.0, 0.0),
        LinearRgba::rgb(0.1, 0.075, 0.07),
        LinearRgba::rgb(0.1, 0.075, 0.07),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(360.0, 360.0).subdivisions(359))),
        MeshMaterial3d(near),
        Transform::from_xyz(0.0, 0.0, -80.0),
        bevy::light::NotShadowCaster,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(6000.0, 6000.0))),
        MeshMaterial3d(far),
        Transform::from_xyz(0.0, -0.3, -80.0),
        bevy::light::NotShadowCaster,
    ));

    // A slab of rock in front of the camera, wet and glossy: the splashes read on it.
    let slab_at = Vec3::new(-5.0, coast::coast_height(-5.0, 19.0) + 0.05, 19.0);
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(3.6, 0.3, 2.6))),
        MeshMaterial3d(std.add(StandardMaterial {
            base_color: Color::srgb(0.1, 0.1, 0.11),
            perceptual_roughness: 0.18,
            reflectance: 0.6,
            ..default()
        })),
        Transform::from_translation(slab_at).with_rotation(Quat::from_rotation_y(0.4)),
        ParticleCollider::cuboid(Vec3::new(1.8, 0.15, 1.3)).with_tag(TAG_SLAB),
    ));

    // The colliders of the world: the sea, the three pieces of land (a plane is a half space, so the
    // land is boxes whose tops are the plateau), the tower and its dome (below, with the lighthouse).
    commands
        .spawn((ParticleCollider::plane().with_tag(TAG_SEA), Transform::from_xyz(0.0, 0.0, 0.0)));
    for (center, half) in [
        (Vec3::new(-10.0, 1.3, 48.0), Vec3::new(90.0, 10.0, 42.0)),
        (Vec3::new(-42.0, 1.3, -9.5), Vec3::new(17.0, 10.0, 15.5)),
        (Vec3::new(26.0, 1.3, -14.5), Vec3::new(15.0, 10.0, 20.5)),
    ] {
        commands.spawn((
            ParticleCollider::cuboid(half).with_tag(TAG_LAND),
            Transform::from_translation(center),
        ));
    }

    // Light: a low, warm sun behind the clouds, and a cold ambient.
    commands.spawn((
        DirectionalLight {
            illuminance: 2600.0,
            color: Color::srgb(1.0, 0.6, 0.38),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::default().looking_to(-sun, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 140.0, ..default() }.build(),
    ));

    // The camera: HDR, bloom, depth prepass (the sea and the beam read it), fog that is the horizon's
    // color, and everything a strike's tracks act on.
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 52f32.to_radians(), ..default() }),
        camera_pose(0.0, 40.0),
        Msaa::Off,
        DepthPrepass,
        Hdr,
        Bloom { intensity: 0.2, ..Bloom::NATURAL },
        DistanceFog {
            color: Color::srgb(0.2, 0.14, 0.125),
            directional_light_color: Color::srgb(1.0, 0.5, 0.28),
            directional_light_exponent: 18.0,
            falloff: FogFalloff::Exponential { density: 0.0115 },
        },
        CameraShake::default(),
        PostPulseTarget::default(),
        LightningFlash {
            center: Vec4::new(0.5, 0.45, 0.0, 0.0),
            color: LinearRgba::rgb(0.6, 0.72, 1.0),
            glow: 0.4,
            gain: 1.0,
            lift: 0.02,
            strength: 0.0,
        },
    ));
}

/// The lighthouse on the headland's tip: a tapered tower in red and white bands, a gallery, a lantern of
/// HDR glass, a dome, the keeper's house; two arms of beam and a light for each.
fn lighthouse(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut std: ResMut<Assets<StandardMaterial>>,
    mut beams: ResMut<Assets<Beam>>,
) {
    let foot = Vec3::new(
        coast::LIGHTHOUSE.x,
        coast::coast_height(coast::LIGHTHOUSE.x, coast::LIGHTHOUSE.y),
        coast::LIGHTHOUSE.y,
    );
    let matte = |c: Color, rough: f32| StandardMaterial {
        base_color: c,
        perceptual_roughness: rough,
        ..default()
    };
    let white = std.add(matte(Color::srgb(0.62, 0.62, 0.6), 0.5));
    let red = std.add(matte(Color::srgb(0.36, 0.05, 0.04), 0.5));
    let dark = std.add(matte(Color::srgb(0.03, 0.03, 0.035), 0.4));
    let glass = std.add(StandardMaterial {
        base_color: Color::BLACK,
        emissive: LinearRgba::new(60.0, 38.0, 14.0, 1.0),
        ..default()
    });
    // The tower: four bands of a frustum that narrows with height.
    let (r0, r1, total) = (2.3f32, 1.45f32, 18.0f32);
    let radius_at = |h: f32| r0 + (r1 - r0) * h / total;
    let mut y = 0.0;
    for (i, h) in [6.0f32, 3.0, 6.0, 3.0].into_iter().enumerate() {
        let frustum =
            ConicalFrustum { radius_top: radius_at(y + h), radius_bottom: radius_at(y), height: h };
        commands.spawn((
            Mesh3d(meshes.add(frustum)),
            MeshMaterial3d(if i % 2 == 0 { white.clone() } else { red.clone() }),
            Transform::from_translation(foot + Vec3::Y * (y + h * 0.5)),
        ));
        y += h;
    }
    // The gallery, its rail, the lantern, the dome.
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(2.25, 0.35))),
        MeshMaterial3d(dark.clone()),
        Transform::from_translation(foot + Vec3::Y * 18.15),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Torus::new(0.04, 2.2))),
        MeshMaterial3d(dark.clone()),
        Transform::from_translation(foot + Vec3::Y * 19.2),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(1.2, 2.2))),
        MeshMaterial3d(glass),
        Transform::from_translation(foot + Vec3::Y * 19.4),
    ));
    for k in 0..6 {
        let a = TAU * k as f32 / 6.0;
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.12, 2.3, 0.12))),
            MeshMaterial3d(dark.clone()),
            Transform::from_translation(foot + Vec3::new(a.cos() * 1.22, 19.4, a.sin() * 1.22)),
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(Cone { radius: 1.7, height: 1.5 })),
        MeshMaterial3d(red.clone()),
        Transform::from_translation(foot + Vec3::Y * 21.25),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.18))),
        MeshMaterial3d(dark.clone()),
        Transform::from_translation(foot + Vec3::Y * 22.1),
    ));
    // The keeper's house and its roof.
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(5.0, 2.2, 3.6))),
        MeshMaterial3d(white.clone()),
        Transform::from_translation(foot + Vec3::new(-9.5, 0.9, 6.5))
            .with_rotation(Quat::from_rotation_y(0.5)),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(5.6, 0.35, 4.2))),
        MeshMaterial3d(dark.clone()),
        Transform::from_translation(foot + Vec3::new(-9.5, 2.4, 6.5))
            .with_rotation(Quat::from_rotation_y(0.5)),
    ));
    // The colliders of the rain: the tower and the dome.
    commands.spawn((
        ParticleCollider::capsule(1.9, 7.5).with_tag(TAG_TOWER),
        Transform::from_translation(foot + Vec3::Y * 9.5),
    ));
    commands.spawn((
        ParticleCollider::sphere(2.0).with_tag(TAG_DOME),
        Transform::from_translation(foot + Vec3::Y * 21.0),
    ));

    // The lantern's light and the two arms of the beam.
    let lantern = foot + Vec3::Y * 19.5;
    commands.insert_resource(Lantern { pos: lantern });
    commands.spawn((
        PointLight {
            intensity: 3.0e6,
            range: 40.0,
            color: Color::srgb(1.0, 0.75, 0.45),
            ..default()
        },
        Transform::from_translation(lantern),
    ));
    let cone = meshes.add(Cone { radius: 1.0, height: 1.0 }.mesh().resolution(40));
    for offset in [0.0, PI] {
        let beam = beams.add(Beam {
            origin: lantern.extend(190.0),
            axis: Vec3::X.extend(15.0),
            color: LinearRgba::rgb(1.0, 0.78, 0.45),
            shape: Vec4::new(2.2, 1.7, 3.0, 0.45),
        });
        // The cone's mesh has a radius and a height of 1: scaled to the beam (the shader reads the real
        // size from `origin.w` and `axis.w`).
        commands.spawn((
            Mesh3d(cone.clone()),
            MeshMaterial3d(beam.clone()),
            Transform::from_translation(lantern).with_scale(Vec3::new(15.0, 190.0, 15.0)),
            BeamArm { offset, material: Some(beam) },
            bevy::light::NotShadowCaster,
            bevy::light::NotShadowReceiver,
        ));
        commands.spawn((
            SpotLight {
                intensity: 6.0e7,
                range: 230.0,
                color: Color::srgb(1.0, 0.82, 0.55),
                inner_angle: 0.02,
                outer_angle: 0.11,
                ..default()
            },
            Transform::from_translation(lantern),
            BeamArm { offset, material: None },
        ));
    }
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

const CALM_READ: u32 = 100;
const GUST_READ: u32 = 215;
/// Frames the script sums the grass's sway over (the kernel's counters, tagged with their frame).
const CALM_WINDOW: std::ops::Range<u32> = 95..125;
const GUST_WINDOW: std::ops::Range<u32> = 200..235;
/// Captures around the strike: just before, at the peak, and long after.
const SHOT_BEFORE: u32 = STRIKE_FRAME - 4;
const SHOT_PEAK: u32 = STRIKE_FRAME + 2;
const SHOT_AFTER: u32 = STRIKE_FRAME + 80;
const GPU_BUDGET_MS: f64 = 3.0;

#[derive(Default, Clone, Copy, Debug)]
struct Sample {
    /// Drops in the air (above 1 m) and their mean velocity along the wind.
    drops: u32,
    mean_along: f32,
    /// Drops under the sea's surface.
    underground: u32,
}

#[derive(Resource, Default)]
struct Script {
    frame: u32,
    calm: Option<Sample>,
    gust: Option<Sample>,
    /// `CpuMirror::updates` of `stats` already taken.
    stats_update: u64,
    /// Wind set by the CPU on each recent frame (`FrameCount`, strength).
    winds: std::collections::VecDeque<(u32, f32)>,
    echo_ok: u32,
    echo_bad: u32,
    /// (sum of the sway, blades) over the calm and the gust windows, by the mirror's own frame.
    calm_sway: (f64, u64),
    gust_sway: (f64, u64),
    luma: [Option<f32>; 3],
    gpu_ms: Vec<f64>,
    visible: u32,
}

/// The mean luminance (linear, every 6 px) of a capture.
fn frame_luma(img: &Image) -> f32 {
    let (w, h) = (img.width(), img.height());
    let (mut sum, mut n) = (0.0, 0u32);
    for y in (0..h).step_by(6) {
        for x in (0..w).step_by(6) {
            if let Ok(p) = img.get_color_at(x, y) {
                let p = p.to_linear();
                sum += 0.2126 * p.red + 0.7152 * p.green + 0.0722 * p.blue;
                n += 1;
            }
        }
    }
    sum / n.max(1) as f32
}

#[allow(clippy::too_many_arguments)]
fn script(
    mut commands: Commands,
    mode: Res<Mode>,
    mut s: ResMut<Script>,
    wind: Res<Wind>,
    frame: Res<FrameCount>,
    types: Res<ParticleTypes>,
    bufs: Res<Bufs>,
    mirrors: Query<&CpuMirror<u32>>,
    mut caps: ResMut<ExampleCaptures>,
    timings: Res<PrismTimings>,
) {
    s.frame += 1;
    // The wind this frame's render (tagged with this `FrameCount` by the readback) takes to the GPU.
    s.winds.push_back((frame.0, wind.strength));
    if s.winds.len() > 600 {
        s.winds.pop_front();
    }
    if *mode != Mode::Check {
        return;
    }
    if s.frame > 100 && timings.supported == Some(true) && s.gpu_ms.len() < 150 {
        s.gpu_ms.push(timings.total_ms());
    }
    // The grass: the kernel's echo of the wind and the sum of the sway, from the readbacks.
    let mirror = |b: &GpuBuffer<u32>| mirrors.iter().find(|m| m.buffer() == b);
    if let (Some(stats_m), Some(counts_m)) = (mirror(&bufs.stats), mirror(&bufs.counts))
        && let (Some(stats), Some(counts)) =
            (stats_m.latest().map(<[u32]>::to_vec), counts_m.latest().map(<[u32]>::to_vec))
        && stats_m.updates() != s.stats_update
    {
        s.stats_update = stats_m.updates();
        let tagged = stats_m.frame();
        let cpu = s.winds.iter().find(|(f, _)| *f == tagged).map(|(_, w)| w.to_bits());
        // (The first frames are the pipelines compiling: the readback is not primed yet.)
        if tagged < 40 {
        } else if cpu == Some(stats[0]) {
            s.echo_ok += 1;
        } else {
            s.echo_bad += 1;
        }
        s.visible = s.visible.max(counts[0]);
        let (sum, n) = (f64::from(stats[2]) / 1000.0, u64::from(stats[3]));
        if CALM_WINDOW.contains(&tagged) {
            s.calm_sway = (s.calm_sway.0 + sum, s.calm_sway.1 + n);
        }
        if GUST_WINDOW.contains(&tagged) {
            s.gust_sway = (s.gust_sway.0 + sum, s.gust_sway.1 + n);
        }
    }
    // The rain: a readback in the calm and in the gust.
    if let Some(buffers) = types.buffers(&RAIN) {
        for (at, calm) in [(CALM_READ, true), (GUST_READ, false)] {
            if s.frame == at {
                let dir = wind.dir;
                commands.readback(buffers.particles()).once().observe(
                    move |ev: On<GpuRead<ParticleCore>>, mut s: ResMut<Script>| {
                        let sample = sample_rain(ev.data(), dir);
                        if calm {
                            s.calm = Some(sample);
                        } else {
                            s.gust = Some(sample);
                        }
                    },
                );
            }
        }
    }
    // The captures around the strike.
    for (name, at) in [("before", SHOT_BEFORE), ("peak", SHOT_PEAK), ("after", SHOT_AFTER)] {
        if s.frame == at {
            caps.request(&mut commands, name);
        }
    }
    for (i, name) in ["before", "peak", "after"].into_iter().enumerate() {
        if s.luma[i].is_none()
            && let Some(img) = caps.get(name)
        {
            s.luma[i] = Some(frame_luma(img));
        }
    }
}

fn sample_rain(core: &[ParticleCore], dir: Vec2) -> Sample {
    let mut s = Sample::default();
    let mut sum = 0.0;
    for p in core.iter().filter(|p| p.life > 0.0) {
        if p.pos.y < -0.2 {
            s.underground += 1;
        }
        if p.pos.y > 1.0 {
            s.drops += 1;
            sum += p.vel.x * dir.x + p.vel.z * dir.y;
        }
    }
    s.mean_along = sum / s.drops.max(1) as f32;
    s
}

fn verify(
    mode: Res<Mode>,
    s: Res<Script>,
    storm: Res<Storm>,
    mixer: Res<Mixer>,
    types: Res<ParticleTypes>,
    timings: Res<PrismTimings>,
    mut check: ResMut<ExampleCheck>,
) {
    if *mode != Mode::Check || s.frame < SHOT_AFTER + 20 {
        return;
    }
    let (Some(calm), Some(gust)) = (s.calm, s.gust) else { return };
    let (Some(before), Some(peak), Some(after)) = (s.luma[0], s.luma[1], s.luma[2]) else {
        return;
    };
    let rain = types.counters(&RAIN).unwrap_or_default();
    let splash = types.counters(&SPLASH).unwrap_or_default();
    let events = types.event_stats(&RAIN).unwrap_or_default();
    // 1. Splashes: one droplet per collision (within the readback skew), events from two surfaces.
    let ratio = splash.born as f32 / (1.0 * rain.collisions.max(1) as f32);
    let rain_ok = rain.collisions > 20_000
        && (0.93..=1.03).contains(&ratio)
        && rain.hits_dropped == 0
        && splash.hits_dropped == 0
        && mixer.by_tag[TAG_SEA as usize] > 200
        && mixer.by_tag[TAG_LAND as usize] > 200
        && u64::from(mixer.total) == events.delivered
        && events.lost == 0
        && calm.underground == 0
        && gust.underground == 0;
    // 2. One wind: the kernel saw what the CPU set, the grass bent more, the rain leaned more.
    let mean = |(sum, n): (f64, u64)| sum / n.max(1) as f64;
    let (calm_sway, gust_sway) = (mean(s.calm_sway), mean(s.gust_sway));
    let wind_ok = s.echo_bad == 0
        && s.echo_ok > 100
        && s.calm_sway.1 > 100_000
        && gust_sway > 3.5 * calm_sway
        // (The calm still blows at 1.9 m/s, and the rain follows it.)
        && calm.mean_along.abs() < 3.0
        && gust.mean_along - calm.mean_along > 6.0;
    // 3. The lightning: brighter at the peak, back to the dark later, and the thunder arrived.
    let lightning_ok = peak > 1.5 * before && after < 1.2 * before && storm.thunder == 1;
    // 4. Timing.
    let (timing_ok, timing) = if timings.supported == Some(true) && !s.gpu_ms.is_empty() {
        let ms = s.gpu_ms.iter().sum::<f64>() / s.gpu_ms.len() as f64;
        (ms < GPU_BUDGET_MS, format!("{ms:.2} ms GPU per frame (budget {GPU_BUDGET_MS} ms)"))
    } else {
        (true, "GPU timestamps unsupported on this device: timing not checked".to_string())
    };
    check.set(
        rain_ok && wind_ok && lightning_ok && timing_ok,
        format!(
            "rain: {} collisions -> {} splash droplets (ratio {ratio:.3}), typed events {} delivered of {} \
             written (lost {}), heard sea {} land {} slab {} tower {} dome {}; wind: kernel echoes ok {} bad \
             {}, mean sway calm {calm_sway:.3} / gust {gust_sway:.3} over {} / {} blades, rain mean speed \
             along the wind calm {:.2} / gust {:.2} m/s ({} / {} drops); lightning: frame luma before \
             {before:.4}, peak {peak:.4}, after {after:.4}, thunder {}; {} blades visible at most; {timing}",
            rain.collisions,
            splash.born,
            events.delivered,
            events.written,
            events.lost,
            mixer.by_tag[1],
            mixer.by_tag[2],
            mixer.by_tag[3],
            mixer.by_tag[4],
            mixer.by_tag[5],
            s.echo_ok,
            s.echo_bad,
            s.calm_sway.1,
            s.gust_sway.1,
            calm.mean_along,
            gust.mean_along,
            calm.drops,
            gust.drops,
            storm.thunder,
            s.visible
        ),
    );
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: a loop of ten seconds with the
/// storm keyed to it (two strikes, a beam that turns half a turn) and the camera on its path.
fn record_preset() -> RecordPreset {
    RecordPreset::new(LOOP)
        .warmup(5.0)
        .xfade(1.5)
        .poster(0.21)
        .out_fps(30)
        .camera(|t, period, tf, _| *tf = camera_pose(t, period))
}
