//! World (VFX session V5): rain that collides with analytic colliders, splashes where it hits,
//! wind from a force field, and typed GPU events that reach Bevy as messages. Original procedural
//! art.
//!
//! - **Rain** (`assets/vfx/weather_rain.wesl`): 14 000 drops a second fall on a yard with a shed, two
//!   crates, a boulder, a lamp post and the ground. The colliders are ordinary entities with a
//!   `ParticleCollider` (box, sphere, capsule, plane) and a tag that says what the surface is; the
//!   rain module says `collide = Colliders`, the emitter's response says a drop dies when it hits.
//! - **Splashes** (`assets/vfx/weather_splash.wesl`): a sub-emitter with
//!   `Spawn::on_collision_of("rain", 3)`: three droplets spawn where each drop hit, along the surface
//!   normal. The GPU does it all; no CPU round trip.
//! - **Wind**: a `ForceField::wind` entity whose strength the script raises (a gust that keeps
//!   pulsing); the rain module reads it with `wind(pos, vel, time)` and the drops bend downwind.
//! - **Typed events**: the module's `on_collide` hook calls `emit_event(.., RainHit { speed, tag })`;
//!   the events cross to the CPU in a ring (about two frames late, never stalling) and arrive as
//!   `ParticleEvent<RainHit>` messages. The example turns them into the numbers on screen: how many
//!   drops hit which surface (what an audio system would play).
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step), by counters and by reading the rain back:
//! 1. **collisions spawn splashes**: the rain's collision counter is large and the splash type
//!    spawned three droplets per collision (within the readback skew);
//! 2. **rain does not pass through the colliders**: no drop is under the ground, and in the column
//!    under the shed's roof (clear of the windward edge) there is none, while the same volume in the
//!    open has hundreds;
//! 3. **the wind shifts the mean velocity**: the drops' mean horizontal velocity in calm air and
//!    in the gust;
//! 4. **GPU events reach the CPU**: messages arrived for the ground and for the roof, every one that
//!    was written was delivered, and no event was lost (`lost == 0`).
//!
//!   cargo run -p bevy_prism --example vfx_weather --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_weather   # exits and prints PASS
use std::time::Duration;

use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::types::ParticleCore;
use bevy_prism::particles::{Collide, ParticleEvent, Spawn};
use bevy_prism::prelude::*;

static RAIN: EmitterType = EmitterType::new("rain");
static SPLASH: EmitterType = EmitterType::new("splash");

/// What the rain module's hook sends to the CPU for each drop that hits something.
#[gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RainHit {
    /// Speed along the surface's normal (m/s).
    speed: f32,
    /// The collider's tag: what it is (`TAG_*`).
    tag: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    name = "weather_rain",
    shader = "vfx/weather_rain.wesl",
    capacity = 20_000,
    collide = Colliders,
    fields,
    on_collide,
    events(RainHit, capacity = 4096)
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
#[particles(name = "weather_splash", shader = "vfx/weather_splash.wesl", capacity = 32768)]
struct Splash {
    #[param]
    speed: f32,
    #[param]
    size: f32,
}

const TAG_GROUND: u32 = 1;
const TAG_ROOF: u32 = 2;
const TAG_CRATE: u32 = 3;
const TAG_ROCK: u32 = 4;
const TAG_LAMP: u32 = 5;

const FRAME: f32 = 1.0 / 60.0;
/// The shed's roof: center, half extents.
const ROOF: Vec3 = Vec3::new(0.0, 3.0, 0.0);
const ROOF_HALF: Vec3 = Vec3::new(3.2, 0.08, 2.2);
/// Frame the gust starts at, and the frames the script reads the rain back at.
const GUST_FRAME: u32 = 100;
const CALM_READ: u32 = 90;
const GUST_READ: u32 = 178;

/// The wind: its field entity, which the script drives.
#[derive(Component)]
struct Gust;

/// What the "audio" heard: drops per surface, from the typed events.
#[derive(Resource, Default)]
struct Mixer {
    by_tag: [u32; 6],
    total: u32,
    /// Sum of the events' ages (frames), to report the latency.
    age_sum: u64,
}

#[derive(Default, Clone, Copy, Debug)]
struct Sample {
    /// Drops in open air (above 0.5 m) and their mean horizontal velocity.
    drops: u32,
    mean_vx: f32,
    /// Drops in the column under the roof, clear of the windward edge, and in the same volume in
    /// the open.
    sheltered: u32,
    open: u32,
    /// Drops under the ground.
    underground: u32,
}

#[derive(Resource, Default)]
struct Script {
    frame: u32,
    calm: Option<Sample>,
    gust: Option<Sample>,
}

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: the script runs the same at any fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — vfx_weather (colliders, force fields, events)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.02, 0.03, 0.06)))
    .init_resource::<Script>()
    .init_resource::<Mixer>()
    .add_vfx_module::<Rain>()
    .add_vfx_module::<Splash>()
    .add_systems(Startup, (setup, scene))
    .add_systems(Update, (gusts, hear, hud, read_back, verify).chain())
    .run()
}

fn setup(
    mut commands: Commands,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut rains: ResMut<Assets<Rain>>,
    mut splashes: ResMut<Assets<Splash>>,
    mut std_mat: ResMut<Assets<StdParticleMaterial>>,
) {
    let rain_material = std_mat
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(1.8));
    let splash_material = std_mat
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(2.6));
    let rain = Rain { half_x: 17.0, half_z: 9.0, top: 12.0, fall: 11.0, width: 0.011 };
    types
        .define(
            &RAIN,
            Emitter::new(rains.add(rain))
                .capacity(20_000)
                .budget(20_000)
                .spawn(Spawn::rate(14_000.0))
                .max_lifetime(6.0)
                // Drops die on the first thing they hit; slower contacts are not events.
                .collision(ParticleCollision { kill: true, event_speed: 2.0, ..default() })
                .collide([Collide::Colliders])
                .render(ParticleRender::stretched(
                    rain_material,
                    Stretch { velocity_scale: 0.03, min_length: 0.0, max_length: 0.9 },
                ))
                .with_stats(),
        )
        .expect("the rain module is registered");
    types
        .define(
            &SPLASH,
            Emitter::new(splashes.add(Splash { speed: 3.2, size: 0.045 }))
                .capacity(32768)
                .budget(32768)
                // Three droplets where each drop hit, in the same frame, along the surface normal.
                .spawn(Spawn::on_collision_of("rain", 3))
                .max_lifetime(0.45)
                .render(ParticleRender::billboard(splash_material))
                .with_stats(),
        )
        .expect("the splash module is registered");
    commands.spawn((
        VfxPlayer::new(
            sets.add(EmitterSet::new().emitter_of("rain", RAIN).emitter_of("splash", SPLASH)),
        )
        .looping()
        .with_prewarm(1.6),
        Transform::default(),
    ));
    // The wind: calm until the script raises it. Gusting (turbulence), blowing toward +x.
    commands.spawn((ForceField::wind(Vec3::X, 0.0).turbulence(0.35, 0.16).coupling(1.7), Gust));
}

fn gusts(script: Res<Script>, time: Res<Time>, mut field: Single<&mut ForceField, With<Gust>>) {
    let t = time.elapsed_secs();
    let ramp = ((script.frame as f32 - GUST_FRAME as f32) / 30.0).clamp(0.0, 1.0);
    // Calm, then a strong wind that keeps pulsing.
    field.strength = ramp * ramp * (3.0 - 2.0 * ramp) * 9.0 * (0.85 + 0.15 * (t * 1.9).sin());
}

/// The yard: ground, shed, crates, boulder and lamp post (each with a collider and a tag), a moon
/// and the camera.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let matte = |c: Color, rough: f32| StandardMaterial {
        base_color: c,
        perceptual_roughness: rough,
        ..default()
    };
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(80.0, 80.0))),
        MeshMaterial3d(mats.add(matte(Color::srgb(0.07, 0.085, 0.11), 0.18))),
        ParticleCollider::plane().with_tag(TAG_GROUND),
    ));
    // The shed: a roof on four posts, with a back wall.
    let wood = mats.add(matte(Color::srgb(0.28, 0.2, 0.14), 0.8));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(ROOF_HALF.x * 2.0, ROOF_HALF.y * 2.0, ROOF_HALF.z * 2.0))),
        MeshMaterial3d(mats.add(matte(Color::srgb(0.2, 0.22, 0.27), 0.5))),
        Transform::from_translation(ROOF),
        ParticleCollider::cuboid(ROOF_HALF).with_tag(TAG_ROOF),
    ));
    let post = meshes.add(Cylinder::new(0.08, 3.0));
    for (x, z) in [(-3.0, -2.0), (3.0, -2.0), (-3.0, 2.0), (3.0, 2.0)] {
        commands.spawn((
            Mesh3d(post.clone()),
            MeshMaterial3d(wood.clone()),
            Transform::from_xyz(x, 1.5, z),
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(6.4, 3.0, 0.12))),
        MeshMaterial3d(wood.clone()),
        Transform::from_xyz(0.0, 1.5, -2.1),
    ));
    // A workbench under the shed (visible through the open front).
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(2.4, 0.9, 0.8))),
        MeshMaterial3d(mats.add(matte(Color::srgb(0.35, 0.25, 0.18), 0.7))),
        Transform::from_xyz(0.4, 0.45, -1.5),
    ));
    // Crates.
    let crate_mesh = meshes.add(Cuboid::new(1.4, 1.0, 1.4));
    let crate_mat = mats.add(matte(Color::srgb(0.33, 0.27, 0.2), 0.75));
    for (x, z, ry) in [(-7.0, 2.5, 0.3f32), (7.5, -1.5, -0.2)] {
        commands.spawn((
            Mesh3d(crate_mesh.clone()),
            MeshMaterial3d(crate_mat.clone()),
            Transform::from_xyz(x, 0.5, z).with_rotation(Quat::from_rotation_y(ry)),
            ParticleCollider::cuboid(Vec3::new(0.7, 0.5, 0.7)).with_tag(TAG_CRATE),
        ));
    }
    // The boulder.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.1).mesh().uv(48, 24))),
        MeshMaterial3d(mats.add(matte(Color::srgb(0.2, 0.21, 0.24), 0.9))),
        Transform::from_xyz(5.0, 0.9, 4.0),
        ParticleCollider::sphere(1.1).with_tag(TAG_ROCK),
    ));
    // The lamp post: a capsule collider, a lantern and the light that makes the rain visible.
    commands
        .spawn((
            Mesh3d(meshes.add(Capsule3d::new(0.1, 3.0))),
            MeshMaterial3d(mats.add(matte(Color::srgb(0.08, 0.08, 0.1), 0.5))),
            Transform::from_xyz(-4.2, 1.6, 3.2),
            ParticleCollider::capsule(0.1, 1.5).with_tag(TAG_LAMP),
        ))
        .with_children(|c| {
            c.spawn((
                Mesh3d(meshes.add(Sphere::new(0.22))),
                MeshMaterial3d(mats.add(StandardMaterial {
                    base_color: Color::BLACK,
                    emissive: LinearRgba::new(9.0, 6.5, 3.0, 1.0),
                    ..default()
                })),
                Transform::from_xyz(0.0, 1.8, 0.0),
            ));
            c.spawn((
                PointLight {
                    intensity: 2_600_000.0,
                    range: 40.0,
                    color: Color::srgb(1.0, 0.82, 0.58),
                    ..default()
                },
                Transform::from_xyz(0.0, 1.9, 0.0),
            ));
        });
    commands.spawn((
        DirectionalLight { illuminance: 600.0, color: Color::srgb(0.55, 0.65, 1.0), ..default() },
        Transform::from_xyz(-6.0, 9.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Msaa::Off,
        Transform::from_xyz(1.0, 2.4, 12.5).looking_at(Vec3::new(0.0, 1.9, 0.0), Vec3::Y),
        DistanceFog {
            color: Color::srgb(0.03, 0.04, 0.08),
            falloff: FogFalloff::Exponential { density: 0.028 },
            ..default()
        },
    ));
}

/// Counts the typed events by what the drop hit.
fn hear(mut hits: MessageReader<ParticleEvent<RainHit>>, mut mixer: ResMut<Mixer>) {
    for e in hits.read() {
        mixer.total += 1;
        mixer.by_tag[(e.payload.tag as usize).min(5)] += 1;
        mixer.age_sum += u64::from(e.age);
    }
}

/// The window title shows the numbers (a `bevy_ui` HUD would be 40 lines for no gain).
fn hud(
    mixer: Res<Mixer>,
    types: Res<ParticleTypes>,
    field: Single<&ForceField, With<Gust>>,
    mut window: Single<&mut Window, With<bevy::window::PrimaryWindow>>,
    mut last: Local<u32>,
) {
    *last += 1;
    if !(*last).is_multiple_of(10) {
        return;
    }
    let c = types.counters(&RAIN).unwrap_or_default();
    let s = types.counters(&SPLASH).unwrap_or_default();
    window.title = format!(
        "vfx_weather: wind {:.1} m/s, {} drops hit, {} splash droplets; heard: ground {} roof {} \
         crates {} boulder {} lamp {}",
        field.strength,
        c.collisions,
        s.born,
        mixer.by_tag[1],
        mixer.by_tag[2],
        mixer.by_tag[3],
        mixer.by_tag[4],
        mixer.by_tag[5]
    );
}

/// Reads the rain back (the particles' hot buffer) twice: in the calm and in the gust.
fn read_back(mut commands: Commands, mut script: ResMut<Script>, types: Res<ParticleTypes>) {
    script.frame += 1;
    let Some(buffers) = types.buffers(&RAIN) else { return };
    for (at, calm) in [(CALM_READ, true), (GUST_READ, false)] {
        if script.frame == at {
            commands.readback(buffers.particles()).once().observe(
                move |ev: On<GpuRead<ParticleCore>>, mut script: ResMut<Script>| {
                    let s = sample(ev.data());
                    if calm {
                        script.calm = Some(s);
                    } else {
                        script.gust = Some(s);
                    }
                },
            );
        }
    }
}

fn sample(core: &[ParticleCore]) -> Sample {
    let mut s = Sample::default();
    let mut vx = 0.0;
    for p in core.iter().filter(|p| p.life > 0.0) {
        if p.pos.y < -0.05 {
            s.underground += 1;
        }
        if p.pos.y > 0.5 {
            s.drops += 1;
            vx += p.vel.x;
        }
        // The column under the roof, clear of the windward (-x) band that wind-blown drops reach.
        let under = |c: Vec3| {
            (p.pos.x - c.x - 1.0).abs() < 1.9
                && (p.pos.z - c.z).abs() < 1.7
                && p.pos.y > 0.25
                && p.pos.y < ROOF.y - 0.2
        };
        s.sheltered += u32::from(under(ROOF));
        s.open += u32::from(under(ROOF + Vec3::new(13.0, 0.0, 0.0)));
    }
    s.mean_vx = vx / s.drops.max(1) as f32;
    s
}

fn verify(
    types: Res<ParticleTypes>,
    mixer: Res<Mixer>,
    script: Res<Script>,
    mut check: ResMut<ExampleCheck>,
) {
    if script.frame < GUST_READ + 12 {
        return;
    }
    let (Some(calm), Some(gust)) = (script.calm, script.gust) else { return };
    let rain = types.counters(&RAIN).unwrap_or_default();
    let splash = types.counters(&SPLASH).unwrap_or_default();
    let events = types.event_stats(&RAIN).unwrap_or_default();
    // 1. Splashes: three droplets per collision, within the readback skew of two counters.
    let ratio = splash.born as f32 / (3.0 * rain.collisions.max(1) as f32);
    let splash_ok = rain.collisions > 2000
        && (0.93..=1.03).contains(&ratio)
        && splash.hits_dropped == 0
        && rain.hits_dropped == 0;
    // 2. The colliders hold: nothing under the ground or the roof, plenty in the open.
    let hold_ok = calm.underground == 0
        && gust.underground == 0
        && calm.sheltered == 0
        && gust.sheltered == 0
        && calm.open > 30
        && gust.open > 30;
    // 3. The wind: calm air has no mean drift, the gust blows downwind.
    let wind_ok = calm.mean_vx.abs() < 0.5 && gust.mean_vx - calm.mean_vx > 2.0;
    // 4. Events: for the ground and the roof, all delivered, none lost.
    let events_ok = mixer.by_tag[TAG_GROUND as usize] > 500
        && mixer.by_tag[TAG_ROOF as usize] > 50
        && events.lost == 0
        && u64::from(mixer.total) == events.delivered
        && events.written >= events.delivered
        && events.written - events.delivered < 4000;
    let latency = mixer.age_sum as f32 / mixer.total.max(1) as f32;
    check.set(
        splash_ok && hold_ok && wind_ok && events_ok,
        format!(
            "collisions {} -> splash droplets {} (ratio {ratio:.3}); drops: calm {:?} / gust {:?}; \
             typed events: delivered {} of {} written, lost {}, mean age {latency:.1} frames, ground {} \
             roof {} crates {} boulder {} lamp {}",
            rain.collisions, splash.born, calm, gust, events.delivered, events.written, events.lost,
            mixer.by_tag[1], mixer.by_tag[2], mixer.by_tag[3], mixer.by_tag[4], mixer.by_tag[5],
        ),
    );
}
