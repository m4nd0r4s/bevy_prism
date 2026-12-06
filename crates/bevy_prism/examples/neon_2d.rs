//! **Neon 2D** (prism-cdw.12, feature `2d`): a vector-style shooter vignette that plays itself. A dart
//! weaves on the left of the screen and shoots down the prisms, hexagons and wedges that drift in from the right.
//! Original art, all of it procedural; nothing is a texture.
//!
//! - **Sprites** (`SpriteSurface`, `assets/sprites/neon_sprite.wesl`): the ship, the enemies, the bullets and the
//!   shockwave rings are all one `SpriteSurface`, a vector figure drawn from a signed distance field as an
//!   emissive HDR outline with an inner line, a white-hot core and a dim fill. `shape` picks the figure, `flash`
//!   whitens it (a hit), `width` thins a ring as it grows.
//! - **The background** (`SurfaceMaterial2d`, `assets/materials/neon_grid.wesl`): a nebula, three layers of
//!   twinkling stars that scroll at different speeds, a ringed planet and a perspective grid that slides toward
//!   the player, all computed from the world position and the time on one rectangle.
//! - **Particles.** Prism's particles are 3D, and there are no 2D particles yet (prism-cdw.28), so the example
//!   layers them: a `Camera2d` draws the sprites and the background into an HDR target, and an **orthographic
//!   `Camera3d`** with the same framing and no clear color draws the particles on top of it, into the same
//!   target. The scene's pixels are the particles' units. The thruster (a looping `.vfx.ron` attached to the
//!   ship), the explosions (flash, sparks, debris shards, embers) and the sparks of each hit are `.vfx.ron`
//!   files in `assets/vfx/neon/` over three small modules.
//! - **Post-processing.** The `Camera3d` on top carries **bloom** and a **CRT** (`PostProcessMaterial`,
//!   `assets/post/neon_crt.wesl`, `core = "both"`): barrel distortion, chromatic aberration, scanlines, a
//!   vignette and a flicker, applied to the whole frame (the 2D scene and the particles).
//!
//! **The loop is a pure function of its phase.** Every enemy, bullet, ring and flash is computed from the loop's
//! time alone (the schedule is fixed: when each enemy enters, where it is when the dart's third bullet kills it),
//! so the 10 s loop closes by itself (the 1 s cross-fade only blends the particles) and the check runs the same
//! at any frame rate. The events (a hit, an explosion) start their particles when the phase crosses their time.
//!
//! Check (`PRISM_EXIT_AFTER=1000`, fixed 1/60 s step), by pixels and counters:
//! 1. **the sprites render**: the dart's outline is found at its place in a capture, and so is each enemy's, by
//!    its own color; the background is lit, structured and moves between two captures;
//! 2. **the particles spawn**: the thruster, the explosions and the hits each spawned what their files ask for
//!    (the GPU counters), and the frame around an explosion is brighter than the one before;
//! 3. **the post effect is active**: the scanlines show as a periodic modulation of the rows' luma (a Fourier
//!    amplitude at their period) with the effect and not without it (`PostWeight(0)`), and the corners are darker.
//!
//! and it reports the timing (hits and explosions in the loop, the time from the first bullet's launch to the kill).
//!
//!   cargo run --release -p bevy_prism --features 2d --example neon_2d
//!   PRISM_EXIT_AFTER=1000 cargo run -p bevy_prism --features 2d --example neon_2d   # exits and prints PASS
//!   scripts/record.sh --features 2d neon_2d
use std::f32::consts::TAU;
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::sprite_render::SpriteMaterial;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordClock,
    RecordPreset, fixed_step_under_check, world_to_capture,
};
use bevy_prism::prelude::*;

// ---------------------------------------------------------------------------------------------
// The materials, post effect and particle modules
// ---------------------------------------------------------------------------------------------

/// Every sprite of the game (`assets/sprites/neon_sprite.wesl`).
#[derive(SpriteSurface, Asset, TypePath, Clone)]
#[sprite(shader = "sprites/neon_sprite.wesl")]
struct NeonSprite {
    #[param]
    color: LinearRgba,
    /// 0 dart, 1 prism, 2 hexagon, 3 wedge, 4 bullet, 5 ring.
    #[param]
    shape: f32,
    /// Brightness (HDR) of the outline.
    #[param]
    glow: f32,
    /// 0..1: whitens the sprite (a ring uses it as its opacity).
    #[param]
    flash: f32,
    /// The stroke, in the sprite's own units (half its size).
    #[param]
    width: f32,
    #[param]
    spin: f32,
}

/// The background (`assets/materials/neon_grid.wesl`).
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
#[material2d(shader = "materials/neon_grid.wesl")]
struct NeonGrid {
    #[param]
    top: LinearRgba,
    #[param]
    bottom: LinearRgba,
    #[param]
    nebula_a: LinearRgba,
    #[param]
    nebula_b: LinearRgba,
    #[param]
    rim: LinearRgba,
    #[param]
    floor: LinearRgba,
    #[param]
    grid_a: LinearRgba,
    #[param]
    grid_b: LinearRgba,
    /// `x` the horizon's world y, `y` the grid's speed, `z` the stars' scroll speed.
    #[param]
    look: Vec4,
}

/// The CRT (`assets/post/neon_crt.wesl`), after the tonemapping, on the camera on top of everything.
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/neon_crt.wesl", stage = AfterTonemap, core = "both")]
struct NeonCrt {
    #[param]
    curve: f32,
    #[param]
    aberration: f32,
    /// Scanlines over the screen's height.
    #[param]
    lines: f32,
    #[param]
    line_dark: f32,
    #[param]
    vignette: f32,
}

/// The thruster's flame.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "neon_jet", shader = "vfx/neon_jet.wesl", capacity = 512)]
struct NeonJet {
    #[param]
    speed: f32,
    #[param]
    spread: f32,
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[gradient]
    fade: ParticleGradient,
}

/// Sparks and shards of explosions and hits.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "neon_spark", shader = "vfx/neon_spark.wesl", capacity = 256)]
struct NeonSpark {
    #[param]
    speed: f32,
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[param]
    drag: f32,
    #[param]
    bias: f32,
    #[param]
    radius: f32,
    #[gradient]
    heat: ParticleGradient,
}

/// The flash of an explosion or a hit.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "neon_flash", shader = "vfx/neon_flash.wesl", capacity = 16)]
struct NeonFlash {
    #[param]
    size: f32,
    #[param]
    life: f32,
    #[param]
    intensity: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    glow: ParticleGradient,
}

// ---------------------------------------------------------------------------------------------
// The schedule: everything is a function of the loop's phase
// ---------------------------------------------------------------------------------------------

const FRAME: f32 = 1.0 / 60.0;
const LOOP: f32 = 10.0;
/// World area that is always visible (pixels).
const VIEW: Vec2 = Vec2::new(1600.0, 900.0);
const ENEMIES: usize = 14;
/// Seconds a bullet takes to reach its target, and between the three bullets of a kill.
const TRAVEL: f32 = 0.36;
const VOLLEY: f32 = 0.17;

struct Kind {
    shape: f32,
    color: LinearRgba,
    size: f32,
    /// Speed toward the left (px/s), and the wobble's amplitude (px).
    vx: f32,
    amp: f32,
}

const KINDS: [Kind; 3] = [
    Kind {
        shape: 1.0,
        color: LinearRgba::new(1.0, 0.08, 0.6, 1.0),
        size: 118.0,
        vx: 150.0,
        amp: 70.0,
    },
    Kind {
        shape: 2.0,
        color: LinearRgba::new(1.0, 0.55, 0.05, 1.0),
        size: 130.0,
        vx: 130.0,
        amp: 30.0,
    },
    Kind {
        shape: 3.0,
        color: LinearRgba::new(0.35, 1.0, 0.12, 1.0),
        size: 112.0,
        vx: 210.0,
        amp: 120.0,
    },
];
const SHIP_COLOR: LinearRgba = LinearRgba::new(0.05, 0.85, 1.0, 1.0);

/// When enemy `k` enters (phase, seconds), how long it lives (it dies at `entry + life`), its lane and kind.
fn enemy_plan(k: usize) -> (f32, f32, f32, usize) {
    let kind = k % 3;
    let entry = 0.7 + 0.64 * k as f32;
    let x_kill = 180.0 + 330.0 * (k as f32 * 0.618 + 0.2).fract();
    let life = (960.0 - x_kill) / KINDS[kind].vx;
    let lane = 290.0 * (k as f32 * 2.399 + 0.5).sin();
    (entry, life, lane, kind)
}

fn enemy_pos(k: usize, age: f32) -> Vec2 {
    let (_, _, lane, kind) = enemy_plan(k);
    let s = &KINDS[kind];
    Vec2::new(960.0 - s.vx * age, lane + s.amp * (age * 2.4 + k as f32).sin())
}

/// Seconds since `event` (a phase), going around the loop.
fn since(event: f32, phase: f32) -> f32 {
    (phase - event).rem_euclid(LOOP)
}

/// The dart: two sweeps up and down the left of the screen per loop.
fn ship_pos(t: f32) -> Vec2 {
    let u = TAU * t / LOOP;
    Vec2::new(
        -590.0 + 26.0 * (3.0 * u).sin(),
        250.0 * (2.0 * u + 0.6).sin() + 45.0 * (5.0 * u).sin(),
    )
}

/// When the bullet `j` (0, 1 or 2) of enemy `k` hits, in absolute time.
fn hit_time(k: usize, j: usize) -> f32 {
    let (entry, life, _, _) = enemy_plan(k);
    entry + life - VOLLEY * (2 - j) as f32
}

/// Where it hits.
fn hit_pos(k: usize, j: usize) -> Vec2 {
    enemy_pos(k, hit_time(k, j) - enemy_plan(k).0)
}

/// Where bullet `j` of enemy `k` starts (the dart's nose when it fires).
fn bullet_start(k: usize, j: usize) -> Vec2 {
    ship_pos((hit_time(k, j) - TRAVEL).rem_euclid(LOOP)) + Vec2::new(66.0, 0.0)
}

#[derive(Component)]
struct Ship;
#[derive(Component)]
struct Enemy(usize);
#[derive(Component)]
struct Ring(usize);
#[derive(Component)]
struct Bullet(usize, usize);
#[derive(Component)]
struct Backdrop;

#[derive(Resource)]
struct Effects {
    jet: Handle<Vfx>,
    boom: Handle<Vfx>,
    hit: Handle<Vfx>,
}

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Free,
    Record,
    Check,
}

/// What happened in the loop so far (events whose time the phase crossed).
#[derive(Resource, Default)]
struct Tally {
    hits: u32,
    booms: u32,
    /// The phase of the previous frame.
    prev: Option<f32>,
}

/// The check's own phase (frames since it was ready, in seconds), if it is running.
#[derive(Resource, Default)]
struct Hold {
    phase: Option<f32>,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_NEON_FREE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — neon_2d".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_sprite_surface::<NeonSprite>()
    .add_surface_material_2d::<NeonGrid>()
    .add_post_process_material::<NeonCrt>()
    .add_vfx_module_data::<NeonJet>()
    .add_vfx_module_data::<NeonSpark>()
    .add_vfx_module_data::<NeonFlash>()
    .insert_resource(mode)
    .insert_resource(ClearColor(Color::srgb(0.01, 0.005, 0.03)))
    .init_resource::<Tally>()
    .init_resource::<Hold>()
    .insert_resource(RecordPreset::new(LOOP).warmup(2.0).xfade(1.0).poster(0.33))
    .add_systems(Startup, setup)
    .add_systems(Update, (follow_target, drive, verify).chain());
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

fn sprite_material(
    skins: &mut Assets<NeonSprite>,
    color: LinearRgba,
    shape: f32,
    glow: f32,
    width: f32,
) -> Handle<NeonSprite> {
    skins.add(NeonSprite { color, shape, glow, flash: 0.0, width, spin: 0.0 })
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut skins: ResMut<Assets<NeonSprite>>,
    mut grids: ResMut<Assets<NeonGrid>>,
) {
    let effects = Effects {
        jet: server.load("vfx/neon/jet.vfx.ron"),
        boom: server.load("vfx/neon/boom.vfx.ron"),
        hit: server.load("vfx/neon/hit.vfx.ron"),
    };
    // The 2D camera draws the scene (HDR, not tonemapped: the camera on top does that once for everything).
    let scaling = ScalingMode::AutoMin { min_width: VIEW.x, min_height: VIEW.y };
    commands.spawn((
        Camera2d,
        Camera { order: 0, ..default() },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: scaling,
            ..OrthographicProjection::default_2d()
        }),
        Hdr,
        Tonemapping::None,
        Msaa::Off,
        // The particle chain has nothing to do for this camera.
        NoPrismViewJobs,
    ));
    // The orthographic 3D camera on top: it draws the particles over the 2D scene, into the same target,
    // then does the bloom, the tonemapping and the CRT for the whole frame. It is the capture camera.
    commands.spawn((
        Camera3d::default(),
        Camera { order: 1, clear_color: ClearColorConfig::None, ..default() },
        ExampleCaptureCamera,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: scaling,
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 0.0, 500.0),
        Hdr,
        Tonemapping::TonyMcMapface,
        Msaa::Off,
        Bloom { intensity: 0.34, ..Bloom::NATURAL },
        NeonCrt { curve: 0.07, aberration: 0.0014, lines: 270.0, line_dark: 0.28, vignette: 0.5 },
        PostWeight(1.0),
    ));
    // The background.
    commands.spawn((
        Backdrop,
        Mesh2d(meshes.add(Rectangle::new(2800.0, 1700.0))),
        MeshMaterial2d(grids.add(NeonGrid {
            top: LinearRgba::rgb(0.012, 0.006, 0.05),
            bottom: LinearRgba::rgb(0.045, 0.01, 0.07),
            nebula_a: LinearRgba::rgb(0.5, 0.05, 0.4),
            nebula_b: LinearRgba::rgb(0.03, 0.3, 0.55),
            rim: LinearRgba::rgb(0.2, 0.7, 1.0),
            floor: LinearRgba::rgb(0.2, 0.0, 0.3),
            grid_a: LinearRgba::rgb(0.9, 0.1, 0.8),
            grid_b: LinearRgba::rgb(0.1, 0.8, 1.0),
            look: Vec4::new(-150.0, 1.1, 95.0, 0.0),
        })),
        Transform::from_xyz(0.0, 0.0, -10.0),
    ));
    // The dart, with its thruster.
    commands
        .spawn((
            Ship,
            Sprite { custom_size: Some(Vec2::splat(132.0)), ..default() },
            SpriteMaterial(sprite_material(&mut skins, SHIP_COLOR, 0.0, 2.6, 0.034)),
            Transform::from_translation(ship_pos(0.0).extend(3.0)),
        ))
        .with_children(|c| {
            c.spawn((
                VfxPlayer::new(effects.jet.clone()).looping(),
                Transform::from_xyz(-60.0, 0.0, 0.0),
            ));
        });
    // The enemies, their shockwave rings and their bullets: one entity each, placed by `drive`.
    let bullet = sprite_material(&mut skins, LinearRgba::rgb(0.45, 1.0, 1.0), 4.0, 3.2, 0.1);
    for k in 0..ENEMIES {
        let kind = &KINDS[enemy_plan(k).3];
        commands.spawn((
            Enemy(k),
            Sprite { custom_size: Some(Vec2::splat(kind.size)), ..default() },
            SpriteMaterial(sprite_material(&mut skins, kind.color, kind.shape, 2.4, 0.04)),
            Transform::from_xyz(2000.0, 0.0, 1.0),
            Visibility::Hidden,
        ));
        commands.spawn((
            Ring(k),
            Sprite { custom_size: Some(Vec2::splat(100.0)), ..default() },
            SpriteMaterial(sprite_material(&mut skins, kind.color, 5.0, 2.4, 0.035)),
            Transform::from_xyz(2000.0, 0.0, 4.0),
            Visibility::Hidden,
        ));
        for j in 0..3 {
            commands.spawn((
                Bullet(k, j),
                Sprite { custom_size: Some(Vec2::new(92.0, 40.0)), ..default() },
                SpriteMaterial(bullet.clone()),
                Transform::from_xyz(2000.0, 0.0, 2.0),
                Visibility::Hidden,
            ));
        }
    }
    commands.insert_resource(effects);
}

/// The 2D camera follows the capture camera's render target (the example harness redirects the capture camera to
/// an offscreen image under a check or a recording; both cameras must draw into the same one).
fn follow_target(
    top: Single<&RenderTarget, With<ExampleCaptureCamera>>,
    mut under: Query<&mut RenderTarget, (With<Camera2d>, Without<ExampleCaptureCamera>)>,
) {
    for mut t in &mut under {
        let same = match (&*t, &**top) {
            (RenderTarget::Image(a), RenderTarget::Image(b)) => a.handle == b.handle,
            (RenderTarget::Image(_), _) | (_, RenderTarget::Image(_)) => false,
            _ => true,
        };
        if !same {
            *t = (**top).clone();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The game, as a function of the phase
// ---------------------------------------------------------------------------------------------

type ShipOnly = (With<Ship>, Without<Enemy>, Without<Ring>, Without<Bullet>);
type EnemyOnly = (Without<Ship>, Without<Ring>, Without<Bullet>);
type RingOnly = (Without<Ship>, Without<Enemy>, Without<Bullet>);
type BulletOnly = (Without<Ship>, Without<Enemy>, Without<Ring>);

/// Places every sprite for the loop's phase, and starts the particles of the events the phase crossed.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    mode: Res<Mode>,
    time: Res<Time>,
    rec: Res<RecordClock>,
    hold: Res<Hold>,
    effects: Res<Effects>,
    mut tally: ResMut<Tally>,
    mut skins: ResMut<Assets<NeonSprite>>,
    mut ship: Query<&mut Transform, ShipOnly>,
    mut enemies: Query<
        (&Enemy, &mut Transform, &mut Visibility, &SpriteMaterial<NeonSprite>),
        EnemyOnly,
    >,
    mut rings: Query<
        (&Ring, &mut Transform, &mut Visibility, &SpriteMaterial<NeonSprite>, &mut Sprite),
        RingOnly,
    >,
    mut bullets: Query<(&Bullet, &mut Transform, &mut Visibility), BulletOnly>,
) {
    let phase = match *mode {
        Mode::Free => time.elapsed_secs() % LOOP,
        Mode::Record => rec.t.unwrap_or(0.0).rem_euclid(LOOP),
        Mode::Check => hold.phase.unwrap_or(0.0).rem_euclid(LOOP),
    };
    // The ship.
    if let Ok(mut t) = ship.single_mut() {
        let p = ship_pos(phase);
        let bank = (ship_pos(phase + 0.02).y - ship_pos(phase - 0.02).y) / 0.04 * 0.0005;
        *t = Transform::from_translation(p.extend(3.0)).with_rotation(Quat::from_rotation_z(bank));
    }
    for (e, mut t, mut vis, m) in &mut enemies {
        let k = e.0;
        let (entry, life, _, kind) = enemy_plan(k);
        let age = since(entry, phase);
        let alive = age < life;
        *vis = if alive { Visibility::Inherited } else { Visibility::Hidden };
        if !alive {
            continue;
        }
        let p = enemy_pos(k, age);
        let roll = if kind == 0 { 0.3 * (age * 3.0 + k as f32).sin() } else { 0.0 };
        let grow = (age / 0.2).min(1.0);
        *t = Transform::from_translation(p.extend(1.0))
            .with_rotation(Quat::from_rotation_z(roll))
            .with_scale(Vec3::splat(0.3 + 0.7 * grow));
        // The flash of the last bullet that hit.
        let flash = (0..3)
            .map(|j| {
                let s = since(hit_time(k, j).rem_euclid(LOOP), phase);
                if s < 0.5 { (-s * 13.0).exp() } else { 0.0 }
            })
            .fold(0.0, f32::max);
        if let Some(mut skin) = skins.get_mut(&m.0) {
            skin.flash = flash;
        }
    }
    for (r, mut t, mut vis, m, mut sprite) in &mut rings {
        let (entry, life, _, _) = enemy_plan(r.0);
        let s = since((entry + life).rem_euclid(LOOP), phase);
        let span = 0.65;
        if s >= span {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Inherited;
        let u = s / span;
        let ease = 1.0 - (1.0 - u).powi(3);
        let at = enemy_pos(r.0, life);
        sprite.custom_size = Some(Vec2::splat(90.0 + 420.0 * ease));
        *t = Transform::from_translation(at.extend(4.0));
        if let Some(mut skin) = skins.get_mut(&m.0) {
            skin.flash = (1.0 - u).powf(1.4);
            skin.width = 0.035 * (1.0 - 0.75 * u);
        }
    }
    for (b, mut t, mut vis) in &mut bullets {
        let (k, j) = (b.0, b.1);
        let th = hit_time(k, j).rem_euclid(LOOP);
        let s = since((th - TRAVEL).rem_euclid(LOOP), phase);
        if s >= TRAVEL {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Inherited;
        let (from, to) = (bullet_start(k, j), hit_pos(k, j));
        let p = from.lerp(to, s / TRAVEL);
        let d = to - from;
        *t = Transform::from_translation(p.extend(2.0))
            .with_rotation(Quat::from_rotation_z(d.y.atan2(d.x)));
    }
    // The events the phase crossed since the last frame: a hit's sparks, an explosion.
    let prev = tally.prev.replace(phase);
    let Some(prev) = prev else { return };
    let moved = (phase - prev).rem_euclid(LOOP);
    if moved <= 0.0 || moved > 0.5 {
        return;
    }
    let crossed = |event: f32| since(event.rem_euclid(LOOP), phase) < moved;
    for k in 0..ENEMIES {
        let (entry, life, _, kind) = enemy_plan(k);
        let color = KINDS[kind].color;
        for j in 0..3 {
            if crossed(hit_time(k, j)) {
                let at = hit_pos(k, j);
                let back = (ship_pos(hit_time(k, j).rem_euclid(LOOP)) - at).normalize_or_zero();
                commands.spawn((
                    VfxPlayer::new(effects.hit.clone())
                        .despawn_when_finished()
                        .with_param("color", color)
                        .with_param("dir", Vec4::new(back.x, back.y, 0.0, 0.0)),
                    Transform::from_translation(at.extend(0.0)),
                ));
                tally.hits += 1;
            }
        }
        if crossed(entry + life) {
            commands.spawn((
                VfxPlayer::new(effects.boom.clone())
                    .despawn_when_finished()
                    .with_param("color", color),
                Transform::from_translation(enemy_pos(k, life).extend(0.0)),
            ));
            tally.booms += 1;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Run {
    warm: Vec<Entity>,
    ready: Option<u32>,
    result: Option<(bool, String)>,
}

/// The module's types' total of a counter.
fn born(types: &ParticleTypes, module: &str) -> u32 {
    types.types_of_module(module).iter().filter_map(|t| types.counters(t)).map(|c| c.born).sum()
}

fn alive(types: &ParticleTypes, module: &str) -> u32 {
    types.types_of_module(module).iter().filter_map(|t| types.counters(t)).map(|c| c.alive).sum()
}

fn luma(c: LinearRgba) -> f32 {
    0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue
}

/// Pixels within `half` px of `at` whose chroma matches `color` and that are bright.
fn matching(img: &Image, at: Vec2, half: f32, color: LinearRgba) -> u32 {
    let m = color.red.max(color.green).max(color.blue);
    let want = [color.red / m, color.green / m, color.blue / m];
    let mut n = 0;
    for y in (at.y - half) as i32..(at.y + half) as i32 {
        for x in (at.x - half) as i32..(at.x + half) as i32 {
            if x < 0 || y < 0 {
                continue;
            }
            let Ok(c) = img.get_color_at(x as u32, y as u32) else { continue };
            let c = c.to_linear();
            let top = c.red.max(c.green).max(c.blue);
            if top < 0.3 {
                continue;
            }
            let d = (c.red / top - want[0]).abs()
                + (c.green / top - want[1]).abs()
                + (c.blue / top - want[2]).abs();
            n += u32::from(d < 0.35);
        }
    }
    n
}

fn mean_luma(img: &Image, at: Vec2, r: f32) -> f32 {
    luma(bevy_prism::example::mean_color(img, at, r))
}

/// The amplitude (relative to the mean) of a periodic modulation of the rows' luma, at the best period near
/// `lines` over the image's height: the scanlines' signature.
fn scan_amp(img: &Image, lines: f32) -> f32 {
    let (w, h) = (img.width(), img.height());
    let rows: Vec<f32> = (h * 3 / 10..h * 7 / 10)
        .map(|y| {
            let (mut s, mut n) = (0.0f32, 0.0f32);
            for x in (w * 3 / 10..w * 7 / 10).step_by(3) {
                if let Ok(c) = img.get_color_at(x, y) {
                    s += luma(c.to_linear());
                    n += 1.0;
                }
            }
            s / n.max(1.0)
        })
        .collect();
    let mean = rows.iter().sum::<f32>() / rows.len() as f32;
    let mut best = 0.0f32;
    for i in 0..60 {
        let period = h as f32 / lines * (0.95 + 0.4 * i as f32 / 60.0);
        let (mut re, mut im) = (0.0, 0.0);
        for (y, v) in rows.iter().enumerate() {
            let a = TAU * (y as f32 + (h * 3 / 10) as f32) / period;
            re += (v - mean) * a.cos();
            im += (v - mean) * a.sin();
        }
        best = best.max(2.0 * (re * re + im * im).sqrt() / rows.len() as f32 / mean.max(1e-4));
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mode: Res<Mode>,
    effects: Res<Effects>,
    types: Res<ParticleTypes>,
    diag: Res<ParticleDiagnostics>,
    tally: Res<Tally>,
    mut hold: ResMut<Hold>,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mut weight: Single<&mut PostWeight, With<ExampleCaptureCamera>>,
    cam: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut run: Local<Run>,
    mut frame: Local<u32>,
) {
    if *mode != Mode::Check {
        return;
    }
    *frame += 1;
    let f = *frame;
    if let Some((ok, detail)) = &run.result {
        check.set(*ok, detail.clone());
        return;
    }
    // Far off to the right: a warm-up of every effect, so the pipelines are built before the check starts.
    if f == 1 {
        for h in [&effects.boom, &effects.hit] {
            run.warm.push(
                commands
                    .spawn((VfxPlayer::new(h.clone()), Transform::from_xyz(9000.0, 0.0, 0.0)))
                    .id(),
            );
        }
    }
    let all_running = ["neon_jet", "neon_spark", "neon_flash"]
        .iter()
        .all(|m| diag.types.iter().any(|t| t.name.contains(m) && t.dispatches > 0));
    if run.ready.is_none() && all_running && f > 3 {
        run.ready = Some(f + 40);
        for e in run.warm.drain(..) {
            commands.entity(e).despawn();
        }
    }
    let Some(ready) = run.ready else { return };
    if f < ready {
        return;
    }
    let d = f - ready;
    hold.phase = Some(d as f32 * FRAME);
    // The first explosion after 2 s: the frames around it.
    let boom_k = (0..ENEMIES)
        .map(|k| (enemy_plan(k).0 + enemy_plan(k).1, k))
        .filter(|(t, _)| *t >= 2.0 && *t < LOOP)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    let boom_frame = (boom_k.0 / FRAME).round() as u32;
    // Captures: before the explosion, after it, a quiet frame with and without the CRT, and a later one.
    let mid = 200;
    for (name, at) in [
        ("pre", boom_frame - 5),
        ("boom", boom_frame + 4),
        ("crt_on", mid),
        ("crt_off", mid + 8),
        ("late", mid + 80),
    ] {
        if d == at {
            caps.request(&mut commands, name);
        }
    }
    weight.0 = if (mid + 4..mid + 12).contains(&d) { 0.0 } else { 1.0 };
    if d < 600 {
        return;
    }
    // The verdict.
    let project =
        |img: &Image, p: Vec2| world_to_capture((cam.0, cam.1), &window, img, p.extend(0.0));
    let (Some(pre), Some(boom), Some(on), Some(off), Some(late)) = (
        caps.get("pre"),
        caps.get("boom"),
        caps.get("crt_on"),
        caps.get("crt_off"),
        caps.get("late"),
    ) else {
        check.set(false, "waiting for the captures");
        return;
    };
    // 1. The sprites, in the "on" capture (the phase of that frame is its frame index times the step).
    let phase_on = mid as f32 * FRAME;
    let scale = on.width() as f32 / VIEW.x;
    let ship_at = ship_pos(phase_on);
    let ship_px = project(on, ship_at).map_or(0, |p| matching(on, p, 70.0 * scale, SHIP_COLOR));
    let mut enemy_rows = vec![];
    let mut enemies_ok = 0;
    for k in 0..ENEMIES {
        let (entry, life, _, kind) = enemy_plan(k);
        let age = since(entry, phase_on);
        // Only the ones fully on screen.
        let p = enemy_pos(k, age);
        if age < life && p.x.abs() < 640.0 && p.y.abs() < 330.0 {
            let n = project(on, p).map_or(0, |px| {
                matching(on, px, 0.5 * KINDS[kind].size * scale, KINDS[kind].color)
            });
            enemy_rows.push((k, n));
            enemies_ok += u32::from(n > 150);
        }
    }
    let lit = |img: &Image| -> f32 {
        let mut n = 0;
        let mut total = 0;
        for y in (0..img.height()).step_by(9) {
            for x in (0..img.width()).step_by(9) {
                if let Ok(c) = img.get_color_at(x, y) {
                    total += 1;
                    n += u32::from(luma(c.to_linear()) > 0.004);
                }
            }
        }
        n as f32 / total.max(1) as f32
    };
    let lit_on = lit(on);
    // The background moves: the same patch of sky, two captures a second and a third apart.
    let sky = Vec2::new(-200.0, 330.0);
    let (sa, sb) = (
        project(on, sky).map_or(0.0, |p| mean_luma(on, p, 90.0 * scale)),
        project(late, sky).map_or(0.0, |p| mean_luma(late, p, 90.0 * scale)),
    );
    let sprites_ok = ship_px > 300 && enemies_ok >= 2 && lit_on > 0.7 && (sa - sb).abs() > 1e-4;
    // 2. The particles: counters, and the explosion's frame brighter than the one before it.
    let (jet, sparks, flash) =
        (born(&types, "neon_jet"), born(&types, "neon_spark"), born(&types, "neon_flash"));
    let boom_at = enemy_pos(boom_k.1, enemy_plan(boom_k.1).1);
    let (before, after) =
        project(pre, boom_at).zip(project(boom, boom_at)).map_or((0.0, 0.0), |(a, b)| {
            (mean_luma(pre, a, 110.0 * scale), mean_luma(boom, b, 110.0 * scale))
        });
    let expected_sparks = (tally.booms * (90 + 18) + tally.hits * 16) as f32;
    let particles_ok = jet > 400
        && alive(&types, "neon_jet") > 50
        && sparks as f32 >= 0.9 * expected_sparks
        && tally.booms >= 6
        && tally.hits >= 18
        && flash >= tally.booms * 2
        && after > 1.4 * before + 0.03;
    // 3. The CRT: the scanlines' amplitude with and without it, and the corners.
    let (amp_on, amp_off) = (scan_amp(on, 270.0), scan_amp(off, 270.0));
    let corner = |img: &Image| {
        let r = img.width() as f32 * 0.04;
        let (w, h) = (img.width() as f32, img.height() as f32);
        mean_luma(img, Vec2::new(r, r), r) + mean_luma(img, Vec2::new(w - r, h - r), r)
    };
    let (corner_on, corner_off) = (corner(on), corner(off));
    let post_ok = amp_on > 0.05 && amp_on > 3.0 * amp_off && corner_on < 0.6 * corner_off.max(0.01);
    let ok = sprites_ok && particles_ok && post_ok;
    // Timing: the first bullet's launch to the kill, in this loop's schedule.
    let k0 = boom_k.1;
    let volley = (hit_time(k0, 2) - (hit_time(k0, 0) - TRAVEL)) * 1000.0;
    let detail = format!(
        "sprites: the dart's outline {ship_px} px, enemies found by color {enemies_ok}/{} ({enemy_rows:?}), the frame is lit on {:.0}% of its samples; \
         the sky patch's luma {sa:.4} then {sb:.4}; particles born: thruster {jet}, sparks {sparks} (the files ask for about {expected_sparks:.0}), \
         flashes {flash}, alive thrusters {}; {} explosions and {} hits; the luma around an explosion {before:.3} -> {after:.3}; CRT: scanline \
         amplitude {amp_on:.3} with it and {amp_off:.3} without, the corners' luma {corner_on:.3} against {corner_off:.3}; timing: the first \
         bullet's launch to the kill {volley:.0} ms, a bullet takes {} ms, the loop is {LOOP} s",
        enemy_rows.len(),
        lit_on * 100.0,
        alive(&types, "neon_jet"),
        tally.booms,
        tally.hits,
        (TRAVEL * 1000.0) as u32,
    );
    check.set(ok, detail.clone());
    run.result = Some((ok, detail));
}
