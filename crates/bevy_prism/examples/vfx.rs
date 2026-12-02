//! Particles with `prism_particles` and `prism_vfx` (Phase 5, ported in VFX session V1): fireworks
//! with a sub-emitter, sparks that bounce off the scene through the prepass depth, and a smoke
//! plume.
//!
//! - `Rocket` (`assets/vfx/rocket.wesl`): rockets that leave in a narrow `shape::cone`, wobble in a
//!   `forces::curl_noise` field and die;
//! - `Burst` (`assets/vfx/burst.wesl`): `on_death_of(rockets, 160)` — 160 colored sparks
//!   spawn where each rocket dies, in the same frame, on a `shape::sphere`, with `forces::drag`,
//!   fall and bounce (`collide = Depth`); a `#[gradient]` takes them from white-hot to an ember and
//!   a `#[curve]` shrinks them;
//! - `Sparks` (`assets/vfx/sparks.wesl`): a grinder throwing sparks against the blocks, drawn as streaks along their velocity (`ParticleRender::stretched`, a custom material; the
//!   emitter's rotation aims a `shape::cone`);
//! - `Smoke` (`assets/vfx/smoke.wesl`): a plume from the chimney, moved by curl noise and drawn by
//!   the built-in `StdParticleMaterial` (a flipbook generated in code, soft-faded against the
//!   depth).
//!
//! The rockets, bursts and sparks are drawn by the `Spark` `SurfaceMaterial` (billboards,
//! `assets/materials/vfx_spark.wesl`); all are sorted back to front on the GPU.
//!
//! The effects are **emitter types** (`Emitter`, `Spawn::rate`, `Spawn::on_death_of`) played by
//! `VfxPlayer`s: the fireworks are one `EmitterSet` (a `rocket` emitter and a `burst` emitter that
//! spawns 160 sparks where each rocket dies), the grinder and the plume are one-emitter sets.
//!
//! Check (`PRISM_EXIT_AFTER`), via each type's counters (`Emitter::with_stats`), the §5.3 checks
//! of Phase 5 in a windowed scene (plus a plume that fills up): spawns of the rate emitters = the
//! ones the CPU requested up to the frame read (within one frame, see `FRAME_LAG`) and = rate ×
//! time, live rockets = spawned − dead (each one dies at the end of its life), no inversions in
//! draw order, no spark tunneling through the floor the camera sees, a plausible live spark count
//! and an exact sub-emitter (explosion spawns = 160 × rocket deaths).
//!
//!   cargo run -p bevy_prism --example vfx --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx   # exits and prints PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::particles::{ParticleCurve, ParticleGradient, Spawn};
use bevy_prism::prelude::*;

#[path = "support/vfx_support.rs"]
mod vfx_support;
use vfx_support::{Spark, Streak, smoke_flipbook};

/// The emitter types, named so the check can read each one's counters.
static ROCKETS: EmitterType = EmitterType::new("rockets");
static BURSTS: EmitterType = EmitterType::new("bursts");
static GRINDER: EmitterType = EmitterType::new("grinder");
static FLECK: EmitterType = EmitterType::new("fleck");
static SMOKE: EmitterType = EmitterType::new("smoke");

/// The readback labels the frame it was requested in; right after the pipelines compile it can
/// describe the frame before, so a count may match the CPU's request of either.
const FRAME_LAG: u32 = 1;

/// Sparks per rocket.
const PER_ROCKET: u32 = 160;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/rocket.wesl", capacity = 256)]
struct Rocket {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/burst.wesl", capacity = 65_536, collide = Depth)]
struct Burst {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[param]
    drag: f32,
    /// Size multiplier over the life.
    #[curve]
    size_over_life: ParticleCurve<f32>,
    /// Multiplies the explosion's color (rgb, above 1 it burns white); a = alpha.
    #[gradient]
    glow: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    /// Hot to cold: the spark's color and alpha.
    #[gradient]
    heat: ParticleGradient,
}

/// The flash where a grinder spark hits the floor: a sub-emitter on the depth collision.
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(name = "grinder_fleck", shader = "vfx/grinder_fleck.wesl", capacity = 8_192)]
struct Fleck {
    #[param]
    size: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/smoke.wesl", capacity = 2_048)]
struct Smoke {
    #[param]
    rise: f32,
    #[param]
    swirl: f32,
    /// Size over the life: puffs swell as they thin out.
    #[curve]
    size_over_life: ParticleCurve<f32>,
    /// Tint and alpha over the life.
    #[gradient]
    tone: ParticleGradient,
}

#[derive(Component)]
enum Role {
    Fireworks,
    Grinder,
    Smoke,
}

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: rockets die (rate × time, lifetimes) at the
    // same frame at 60 or 240 fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — vfx (fireworks and sparks)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.02, 0.025, 0.05)))
    .add_vfx_module::<Rocket>()
    .add_vfx_module::<Burst>()
    .add_vfx_module::<Sparks>()
    .add_vfx_module::<Smoke>()
    .add_vfx_module::<Fleck>()
    .add_surface_material::<Spark>()
    .add_surface_material::<Streak>()
    .add_systems(Startup, (setup, scene))
    .add_systems(Update, verify)
    .run()
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut sparks: ResMut<Assets<Spark>>,
    mut streaks: ResMut<Assets<Streak>>,
    mut rockets: ResMut<Assets<Rocket>>,
    mut bursts: ResMut<Assets<Burst>>,
    mut grinders: ResMut<Assets<Sparks>>,
    mut smokes: ResMut<Assets<Smoke>>,
    mut flecks: ResMut<Assets<Fleck>>,
    mut puffs: ResMut<Assets<StdParticleMaterial>>,
) {
    let mut material = |intensity: f32| {
        ParticleRender::billboard(sparks.add(Spark { intensity, instances: gpu.buffer_uninit(1) }))
    };
    let floor = ParticleCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() };
    let mut define = |ty: &EmitterType, emitter: Emitter| {
        types.define(ty, emitter).expect("the module is registered");
    };
    define(
        &ROCKETS,
        Emitter::new(rockets.add(Rocket { speed: 8.5, gravity: 4.0 }))
            .spawn(Spawn::rate(2.5))
            .render(material(1.2))
            .sort(ParticleSort::BackToFront)
            .with_stats(),
    );
    // White-hot, then the rocket's color, then an ember that fades; shrinking as it burns.
    let glow = ParticleGradient::keys([
        (0.0, LinearRgba::new(2.0, 2.0, 2.0, 1.0)),
        (0.15, LinearRgba::new(1.2, 1.2, 1.2, 1.0)),
        (0.7, LinearRgba::new(0.8, 0.55, 0.45, 0.7)),
        (1.0, LinearRgba::new(0.25, 0.1, 0.08, 0.0)),
    ]);
    let burst = Burst {
        speed: 5.5,
        gravity: 6.0,
        drag: 0.6,
        size_over_life: ParticleCurve::keys([(0.0, 1.5), (0.12, 1.0), (0.7, 0.85), (1.0, 0.25)]),
        glow,
    };
    define(
        &BURSTS,
        Emitter::new(bursts.add(burst))
            .spawn(Spawn::on_death_of("rocket", PER_ROCKET))
            .render(material(1.4))
            .sort(ParticleSort::BackToFront)
            .collision(floor)
            .with_stats(),
    );
    let heat = ParticleGradient::keys([
        (0.0, LinearRgba::new(2.2, 1.9, 1.2, 1.0)),
        (0.35, LinearRgba::new(1.6, 0.7, 0.2, 1.0)),
        (1.0, LinearRgba::new(0.5, 0.08, 0.02, 0.0)),
    ]);
    let grinder = Sparks {
        speed: 9.0,
        gravity: 9.8,
        size_over_life: ParticleCurve::keys([(0.0, 1.0), (1.0, 0.3)]),
        heat,
    };
    // A flash where a spark hits the floor: a sub-emitter on the grinder's DEPTH collision.
    define(
        &FLECK,
        Emitter::new(flecks.add(Fleck { size: 0.16 }))
            .capacity(8_192)
            .budget(8_192)
            .spawn(Spawn::on_collision_of("grinder", 1))
            .max_lifetime(0.2)
            .render(material(2.0))
            .with_stats(),
    );
    define(
        &GRINDER,
        Emitter::new(grinders.add(grinder))
            .spawn(Spawn::rate(6_000.0))
            // The grinder's sparks are streaks along their velocity (`ParticleRender::stretched`
            // with a custom material that calls the particle hook `stretched`).
            .render(ParticleRender::stretched(
                streaks.add(Streak {
                    intensity: 1.6,
                    stretch: Vec4::new(0.03, 0.0, 1.4, 0.0),
                    instances: gpu.buffer_uninit(1),
                    extras: gpu.buffer_uninit(1),
                }),
                Stretch::default(),
            ))
            .sort(ParticleSort::BackToFront)
            .collision(floor)
            .with_stats(),
    );
    // The plume: the built-in material with a generated flipbook; no WESL for the look.
    let puff = puffs.add(
        StdParticleMaterial::default()
            .with_texture(gpu.images().add(smoke_flipbook()))
            .with_flipbook(Flipbook { columns: 4, rows: 4, fps: 0.0, blend_frames: true })
            .with_soft_fade(0.8)
            .with_tint(LinearRgba::new(0.9, 0.92, 1.0, 1.0)),
    );
    let smoke = Smoke {
        rise: 1.3,
        swirl: 2.2,
        size_over_life: ParticleCurve::keys([(0.0, 0.5), (0.3, 1.0), (1.0, 1.9)]).smooth(),
        tone: ParticleGradient::keys([
            (0.0, LinearRgba::new(0.9, 0.85, 0.8, 0.0)),
            (0.12, LinearRgba::new(0.55, 0.55, 0.58, 0.4)),
            (1.0, LinearRgba::new(0.35, 0.37, 0.42, 0.0)),
        ]),
    };
    define(
        &SMOKE,
        Emitter::new(smokes.add(smoke))
            .spawn(Spawn::rate(28.0))
            .render(ParticleRender::billboard(puff))
            .sort(ParticleSort::BackToFront)
            .with_stats(),
    );
    // The effects: the fireworks are two emitters in one set (the burst is a sub-emitter of the
    // rocket); the others are one emitter each.
    let fireworks =
        sets.add(EmitterSet::new().emitter_of("rocket", ROCKETS).emitter_of("burst", BURSTS));
    commands.spawn((
        VfxPlayer::new(fireworks),
        Transform::from_xyz(0.0, 0.2, -3.0),
        Role::Fireworks,
    ));
    commands.spawn((
        VfxPlayer::new(
            sets.add(EmitterSet::new().emitter_of("grinder", GRINDER).emitter_of("fleck", FLECK)),
        ),
        // The cone points along its +Y: turn it to throw the sparks along +X.
        Transform::from_xyz(-6.0, 1.2, 1.5).with_rotation(Quat::from_rotation_z(-FRAC_PI_2)),
        Role::Grinder,
    ));
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(SMOKE))),
        Transform::from_xyz(4.6, 2.5, -0.6),
        Role::Smoke,
    ));
}

/// Floor, a few blocks and the camera with the prepass the collision reads.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = |c: Color, mats: &mut Assets<StandardMaterial>| {
        mats.add(StandardMaterial { base_color: c, perceptual_roughness: 0.7, ..default() })
    };
    let ground = mat(Color::srgb(0.12, 0.13, 0.16), &mut mats);
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 60.0))),
        MeshMaterial3d(ground),
    ));
    let block = meshes.add(Cuboid::new(1.2, 1.2, 1.2));
    for (i, x) in [-2.5f32, 0.0, 2.5].into_iter().enumerate() {
        let c = Color::hsl(200.0 + 40.0 * i as f32, 0.35, 0.35);
        commands.spawn((
            Mesh3d(block.clone()),
            MeshMaterial3d(mat(c, &mut mats)),
            Transform::from_xyz(x, 0.6, 2.0 - i as f32 * 0.5),
        ));
    }
    // The chimney the plume rises from.
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(0.35, 2.4))),
        MeshMaterial3d(mat(Color::srgb(0.22, 0.2, 0.2), &mut mats)),
        Transform::from_xyz(4.6, 1.2, -0.6),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 1500.0, ..default() },
        Transform::from_xyz(3.0, 8.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 3.5, 16.0).looking_at(Vec3::new(0.0, 4.2, 0.0), Vec3::Y),
        Msaa::Off, // the collision reads the prepass depth/normal without MSAA
        DepthPrepass,
        NormalPrepass,
    ));
}

#[derive(Default)]
struct Seen {
    reads: u32,
    max_inversions: u32,
    max_tunnel: u32,
    max_grinder: u32,
    max_burst: u32,
    max_smoke: u32,
    /// Flecks spawned by the depth collisions of the grinder, and those collisions, in the last read.
    flecks: (u32, u32),
    deaths: u32,
    exact: Option<bool>,
    /// Per type (rockets, grinder, smoke): the counted spawns have matched the CPU's requests
    /// (the startup, while the pipelines compile, is not checked).
    synced: [bool; 3],
    /// Reads where the counted spawns were neither the CPU's requests up to the frame read nor
    /// up to the frame before, and the number of reads checked.
    spawn_mismatch: u32,
    spawn_checked: u32,
    /// Live rockets = spawned − dead in every read.
    conserved: Option<bool>,
}

/// Check via the counters of the four types.
fn verify(
    types: Res<ParticleTypes>,
    graph: Res<PrismGraph>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Seen>,
    mut last: Local<u64>,
) {
    let c = |t: &EmitterType| types.counters(t).unwrap_or_default();
    let (rockets, bursts, grinder, smoke) = (c(&ROCKETS), c(&BURSTS), c(&GRINDER), c(&SMOKE));
    if grinder.updates == *last || grinder.updates == 0 {
        return;
    }
    *last = grinder.updates;
    s.reads += 1;
    for e in [&rockets, &bursts, &grinder, &smoke] {
        s.max_inversions = s.max_inversions.max(e.inversions);
    }
    s.max_tunnel = s.max_tunnel.max(bursts.tunnel).max(grinder.tunnel);
    s.max_grinder = s.max_grinder.max(grinder.alive);
    s.max_burst = s.max_burst.max(bursts.alive);
    s.max_smoke = s.max_smoke.max(smoke.alive);
    s.flecks = (c(&FLECK).born, grinder.collisions);
    // Spawned (GPU) = requested by the CPU up to the frame read (or the one before), for the rate
    // emitters; and the requests themselves follow rate × time.
    for (i, (ty, c)) in
        [(&ROCKETS, rockets), (&GRINDER, grinder), (&SMOKE, smoke)].into_iter().enumerate()
    {
        let want = types.spawned_until(ty, c.frame);
        let before = types.spawned_until(ty, c.frame.saturating_sub(FRAME_LAG));
        let matches = want == Some(u64::from(c.born)) || before == Some(u64::from(c.born));
        if !s.synced[i] {
            s.synced[i] = c.born > 0 && matches;
        } else if want.is_some() {
            s.spawn_checked += 1;
            s.spawn_mismatch += u32::from(!matches);
        }
    }
    let conserved = rockets.alive + rockets.deaths == rockets.born;
    s.conserved = Some(s.conserved.unwrap_or(true) && conserved);
    // Exact sub-emitter: both counters read from the same frame.
    if rockets.frame == bursts.frame && rockets.deaths > 0 {
        s.deaths = rockets.deaths;
        let ok = bursts.born == PER_ROCKET * rockets.deaths;
        s.exact = Some(s.exact.unwrap_or(true) && ok);
    }
    let ok = s.reads >= 30
        && s.spawn_checked >= 30
        && s.spawn_mismatch == 0
        && s.conserved == Some(true)
        && s.max_inversions == 0
        && s.max_tunnel <= 10
        && s.max_grinder > 1000
        && s.max_burst > 0
        && s.max_smoke > 20
        // The depth collisions of the grinder spawn a fleck each (the frame after: within a few
        // frames' worth of the collision counter).
        && s.flecks.0 > 20
        && (s.flecks.0 as f32) >= 0.6 * s.flecks.1 as f32
        && s.flecks.0 <= s.flecks.1
        && s.exact == Some(true)
        && !graph.has_errors();
    check.set(
        ok,
        format!(
            "{} reads: spawned vs the CPU's requests (rate × time): {} mismatches in {} checks; \
             live rockets = spawned − dead: {:?}; inversions {}; crossed the floor: max {}; live \
             sparks up to {}; explosions: {} rockets dead, spawns = {PER_ROCKET} × deaths: {:?} \
             (up to {} alive); smoke up to {}; flecks on the grinder's depth collisions (spawned, collisions): {:?}",
            s.reads,
            s.spawn_mismatch,
            s.spawn_checked,
            s.conserved,
            s.max_inversions,
            s.max_tunnel,
            s.max_grinder,
            s.deaths,
            s.exact,
            s.max_burst,
            s.max_smoke,
            s.flecks
        ),
    );
}
