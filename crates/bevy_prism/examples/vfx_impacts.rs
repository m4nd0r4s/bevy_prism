//! Instances (VFX session V2): hundreds of impacts per second through `VfxCommands::emit`, some
//! `play_vfx` one-shots, and a looping effect attached to a moving drone that is stopped gracefully.
//!
//! - **Impacts** (`assets/vfx/impact_spark.wesl`, `impact_puff.wesl`): a gunfight against the
//!   ground and the wall. Every hit is one `vfx.emit(&IMPACT_SPARKS, position, normal, 12)` and
//!   one `emit_user(&IMPACT_DUST, ..)`: a record in the type's buffer, no entity. All the emits of
//!   a frame are one upload and one spawn dispatch per type. `in.emit_position`, `in.emit_normal`
//!   and `in.emit_user` (the surface kind) reach the module's `spawn()`.
//! - **One-shots** (`commands.play_vfx(blast, transform)`): a blast with two emitters (fire and
//!   debris) that despawns itself when its last particle is dead. One of them scales its debris
//!   and fire through the instance's own parameters (`VfxPlayer::with_params`).
//! - **Attached** (`VfxPlayer::new(torch).looping()` as a child of the drone): flame and embers
//!   that follow the drone, stopped gracefully (`StopMode::Graceful`) later in the script.
//!   A campfire shows `with_prewarm`.
//! - **Budgets and culling**: a `confetti` type with room for 8 instances is asked for 24 at once
//!   (`on_budget_full(Skip)`): the ones that do not fit are refused and the type is reported as
//!   saturated. Two ambient effects sit behind the camera: culled instances are simulated but not
//!   drawn, or (`simulate_when_culled(false)`) not even simulated.
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step; the numbers are per frame, not per second):
//! 1. the dispatches the impact types record per frame are the same at a low load (4 impacts per
//!    frame) and at 5 times the load, and the live particles grow with it;
//! 2. the saturated `confetti` type is reported (`refused`, `saturated`) and the refused players
//!    are `Finished`;
//! 3. a `Graceful` stop goes `Stopping` then `Finished` (not at once), and the entity despawns;
//! 4. culled instances are not drawn (`drawn = 0` while particles are alive) and the frozen one
//!    spawns nothing;
//! 5. the one-shots despawn themselves and return their slices.
//!
//!   cargo run -p bevy_prism --example vfx_impacts --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_impacts   # exits and prints PASS
//!
//! Benchmark of the v1 path against the arena (`PRISM_IMPACTS_BENCH=arena|v1`, one-shots of 48
//! particles, `PRISM_IMPACTS_PER_FRAME` of them per frame (5 by default: about 230 alive at once; `PRISM_IMPACTS_EVERY=k` plays them every k-th frame),
//! with `PRISM_GPU_TIMINGS=1`): `v1` plays each one with a `ParticleEffect` (its own buffers and
//! dispatches), `arena` with `play_vfx`. The v1 path stops working at about 150 live one-shots: it
//! records so many dispatches that Metal runs out of command buffers (4096) and the device is lost.
use std::time::Duration;

use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::{Bounds, ParticleCurve, ParticleGradient, Spawn};
use bevy_prism::prelude::*;

#[path = "support/vfx_support.rs"]
mod vfx_support;
use vfx_support::{Spark, smoke_flipbook};

static IMPACT_SPARKS: EmitterType = EmitterType::new("impact_sparks");
static IMPACT_DUST: EmitterType = EmitterType::new("impact_dust");
static BLAST_FIRE: EmitterType = EmitterType::new("blast_fire");
static BLAST_DEBRIS: EmitterType = EmitterType::new("blast_debris");
static TORCH_FLAME: EmitterType = EmitterType::new("torch_flame");
static TORCH_EMBERS: EmitterType = EmitterType::new("torch_embers");
static AMBIENT_SIM: EmitterType = EmitterType::new("ambient_sim");
static AMBIENT_FROZEN: EmitterType = EmitterType::new("ambient_frozen");
static CONFETTI: EmitterType = EmitterType::new("confetti");
static BENCH: EmitterType = EmitterType::new("bench");

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/impact_spark.wesl", capacity = 64)]
struct ImpactSpark {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    /// White-hot to an ember.
    #[gradient]
    heat: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/impact_puff.wesl", capacity = 1024)]
struct ImpactPuff {
    #[param]
    rise: f32,
    #[param]
    life: f32,
    /// 1: tint by the surface kind of the hit.
    #[param]
    kinds: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    tone: ParticleGradient,
}

#[derive(Resource)]
struct Sets {
    blast: Handle<EmitterSet>,
    big_blast: Handle<EmitterSet>,
    confetti: Handle<EmitterSet>,
    bench: Handle<EmitterSet>,
}

#[derive(Component)]
struct StoppableTorch;

#[derive(Component)]
struct Drone;

#[derive(Component)]
struct Blast;

#[derive(Component)]
struct Confetti;

/// The v1 path of the benchmark: a `ParticleEffect` per one-shot, despawned when it should be over.
#[derive(Component)]
struct Lifetime(Timer);

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: the script runs the same at any fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — vfx_impacts (instances)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.02, 0.025, 0.05)))
    .init_resource::<Script>()
    .add_vfx_module::<ImpactSpark>()
    .add_vfx_module::<ImpactPuff>()
    .add_surface_material::<Spark>()
    .add_systems(Startup, (setup, scene))
    .add_systems(Update, (drive, orbit, bench, verify).chain())
    .run()
}

/// A cheap integer hash for the scripted randomness (the same on every run).
fn hash(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1 << 24) as f32
}

fn heat() -> ParticleGradient {
    ParticleGradient::keys([
        (0.0, LinearRgba::new(2.4, 2.1, 1.4, 1.0)),
        (0.4, LinearRgba::new(1.8, 0.8, 0.25, 1.0)),
        (1.0, LinearRgba::new(0.5, 0.1, 0.03, 0.0)),
    ])
}

fn smoke_tone(a: f32) -> ParticleGradient {
    ParticleGradient::keys([
        (0.0, LinearRgba::new(0.9, 0.86, 0.8, 0.0)),
        (0.15, LinearRgba::new(0.7, 0.68, 0.66, 0.6 * a)),
        (1.0, LinearRgba::new(0.4, 0.4, 0.42, 0.0)),
    ])
}

fn fire_tone() -> ParticleGradient {
    ParticleGradient::keys([
        (0.0, LinearRgba::new(1.4, 0.9, 0.35, 0.0)),
        (0.15, LinearRgba::new(1.3, 0.55, 0.12, 0.9)),
        (0.6, LinearRgba::new(0.7, 0.18, 0.04, 0.5)),
        (1.0, LinearRgba::new(0.15, 0.05, 0.03, 0.0)),
    ])
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut sparks_mat: ResMut<Assets<Spark>>,
    mut sparks: ResMut<Assets<ImpactSpark>>,
    mut puffs: ResMut<Assets<ImpactPuff>>,
    mut std_mat: ResMut<Assets<StdParticleMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut body_mats: ResMut<Assets<StandardMaterial>>,
) {
    let flipbook = gpu.images().add(smoke_flipbook());
    let mut spark_render = |intensity: f32| {
        ParticleRender::billboard(
            sparks_mat.add(Spark { intensity, instances: gpu.buffer_uninit(1) }),
        )
    };
    let mut puff_render = |blend: Blend, tint: LinearRgba, emissive: f32, soft: f32| {
        ParticleRender::billboard(
            std_mat.add(
                StdParticleMaterial::default()
                    .with_texture(flipbook.clone())
                    .with_flipbook(Flipbook { columns: 4, rows: 4, fps: 0.0, blend_frames: true })
                    .with_blend(blend)
                    .with_soft_fade(soft)
                    .with_emissive_scale(emissive)
                    .with_tint(tint),
            ),
        )
    };
    let white = LinearRgba::WHITE;
    let spark = |speed: f32| ImpactSpark { speed, gravity: 9.8, heat: heat() };
    // Puffs swell from a third of their size to one and a half times it.
    let puff = |rise: f32, life: f32, kinds: f32, size: f32, tone: ParticleGradient| ImpactPuff {
        rise,
        life,
        kinds,
        size_over_life: ParticleCurve::keys([(0.0, 0.3 * size), (0.35, size), (1.0, 1.5 * size)])
            .smooth(),
        tone,
    };
    let mut define = |ty: &EmitterType, e: Emitter| {
        types.define(ty, e).expect("registered modules");
    };

    // Impacts, from `emit`: a few slices each, spread over them.
    define(
        &IMPACT_SPARKS,
        Emitter::new(sparks.add(spark(5.0)))
            .capacity(4096)
            .budget(4096 * 4)
            .emit_slices(4)
            .render(spark_render(2.2))
            .sort(ParticleSort::BackToFront)
            .with_stats(),
    );
    define(
        &IMPACT_DUST,
        Emitter::new(puffs.add(puff(0.8, 1.1, 1.0, 0.45, smoke_tone(0.3))))
            .capacity(2048)
            .budget(2048 * 2)
            .emit_slices(2)
            .render(puff_render(Blend::AlphaBlend, white, 1.0, 0.5))
            .sort(ParticleSort::BackToFront)
            .with_stats(),
    );
    // The blast, from `play_vfx`: instances of two types, 8 at a time.
    define(
        &BLAST_FIRE,
        Emitter::new(puffs.add(puff(2.2, 0.9, 0.0, 1.6, fire_tone())))
            .capacity(256)
            .budget(256 * 8)
            .spawn(Spawn::burst(28))
            .max_lifetime(1.3)
            .render(puff_render(Blend::Additive, LinearRgba::new(1.0, 0.8, 0.6, 1.0), 2.5, 0.4))
            .sort(ParticleSort::BackToFront),
    );
    define(
        &BLAST_DEBRIS,
        Emitter::new(sparks.add(spark(7.0)))
            .capacity(128)
            .budget(128 * 8)
            .spawn(Spawn::burst(90))
            .max_lifetime(0.75)
            .render(spark_render(1.3))
            .sort(ParticleSort::BackToFront),
    );
    // The torch, attached: the flame has a known longest life, the embers do not say (so the
    // end of the effect is found by reading the particle count back).
    define(
        &TORCH_FLAME,
        Emitter::new(puffs.add(puff(1.4, 0.55, 0.0, 0.7, fire_tone())))
            .capacity(128)
            .budget(128 * 2)
            .spawn(Spawn::rate(90.0))
            .max_lifetime(0.8)
            .render(puff_render(Blend::Additive, LinearRgba::new(1.0, 0.8, 0.6, 1.0), 2.5, 0.3))
            .sort(ParticleSort::BackToFront),
    );
    define(
        &TORCH_EMBERS,
        Emitter::new(sparks.add(spark(1.6)))
            .capacity(64)
            .budget(64 * 2)
            .spawn(Spawn::rate(14.0))
            .render(spark_render(1.0)),
    );
    // Culled: behind the camera. One is still simulated, one is not.
    let ambient = |puffs: &mut Assets<ImpactPuff>, simulate: bool| {
        Emitter::new(puffs.add(ImpactPuff {
            rise: 0.6,
            life: 2.0,
            kinds: 0.0,
            size_over_life: ParticleCurve::linear(0.5, 1.0),
            tone: smoke_tone(0.4),
        }))
        .capacity(256)
        .budget(256)
        .spawn(Spawn::rate(90.0))
        .max_lifetime(2.6)
        .bounds(Bounds::radius(2.0))
        .simulate_when_culled(simulate)
        .with_stats()
    };
    define(&AMBIENT_SIM, ambient(&mut puffs, true));
    define(&AMBIENT_FROZEN, ambient(&mut puffs, false));
    // Too many at once: room for 8 instances only.
    define(
        &CONFETTI,
        Emitter::new(sparks.add(spark(3.0)))
            .capacity(16)
            .budget(16 * 8)
            .spawn(Spawn::burst(16))
            .max_lifetime(0.75)
            .on_budget_full(BudgetPolicy::Skip),
    );
    // For the benchmark: one type, many one-shots.
    define(
        &BENCH,
        Emitter::new(sparks.add(spark(6.0)))
            .capacity(64)
            .budget(64 * 512)
            .spawn(Spawn::burst(48))
            .max_lifetime(0.7)
            .render(spark_render(1.0))
            .on_budget_full(BudgetPolicy::Steal),
    );

    let torch = sets
        .add(EmitterSet::new().emitter_of("flame", TORCH_FLAME).emitter_of("embers", TORCH_EMBERS));
    commands.insert_resource(Sets {
        blast: sets.add(
            EmitterSet::new().emitter_of("fire", BLAST_FIRE).emitter_of("debris", BLAST_DEBRIS),
        ),
        big_blast: sets.add(
            EmitterSet::new().emitter_of("fire", BLAST_FIRE).emitter_of("debris", BLAST_DEBRIS),
        ),
        confetti: sets.add(EmitterSet::single_of(CONFETTI)),
        bench: sets.add(EmitterSet::single_of(BENCH)),
    });
    // The benchmark plays nothing else, so its numbers are the one-shots' alone.
    if std::env::var("PRISM_IMPACTS_BENCH").is_ok() {
        return;
    }
    // The drone carries a torch that is stopped later; the campfire starts already burning.
    let drone =
        commands
            .spawn((
                Drone,
                Name::new("drone"),
                Mesh3d(meshes.add(Sphere::new(0.28).mesh().uv(24, 12))),
                MeshMaterial3d(body_mats.add(StandardMaterial {
                    base_color: Color::srgb(0.5, 0.52, 0.58),
                    ..default()
                })),
                Transform::from_xyz(5.0, 3.0, 0.0),
            ))
            .id();
    commands.spawn((
        VfxPlayer::new(torch.clone()).looping().despawn_when_finished(),
        StoppableTorch,
        ChildOf(drone),
        Transform::from_xyz(0.0, -0.3, 0.0),
    ));
    commands.spawn((
        VfxPlayer::new(torch).looping().with_prewarm(1.0),
        Transform::from_xyz(-5.5, 0.0, 1.5),
    ));
    // Culled effects, behind the camera.
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(AMBIENT_SIM))),
        Transform::from_xyz(0.0, 1.0, 60.0),
    ));
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(AMBIENT_FROZEN))),
        Transform::from_xyz(0.0, 1.0, 60.0),
    ));
}

/// Ground, a wall, a few crates, the drone's body, and the camera with the prepass that soft
/// particles read.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mut mat = |c: Color| {
        mats.add(StandardMaterial { base_color: c, perceptual_roughness: 0.75, ..default() })
    };
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 60.0))),
        MeshMaterial3d(mat(Color::srgb(0.13, 0.14, 0.17))),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(24.0, 6.0, 0.4))),
        MeshMaterial3d(mat(Color::srgb(0.2, 0.22, 0.27))),
        Transform::from_xyz(0.0, 3.0, -6.2),
    ));
    let crate_mesh = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    for (i, (x, z)) in
        [(-8.0f32, -3.0f32), (-2.5, -4.0), (3.0, -4.5), (8.0, -2.5)].into_iter().enumerate()
    {
        commands.spawn((
            Mesh3d(crate_mesh.clone()),
            MeshMaterial3d(mat(Color::hsl(210.0 + 25.0 * i as f32, 0.3, 0.32))),
            Transform::from_xyz(x, 0.5, z).with_rotation(Quat::from_rotation_y(0.4 * i as f32)),
        ));
    }
    commands.spawn((
        DirectionalLight { illuminance: 2500.0, ..default() },
        Transform::from_xyz(3.0, 8.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 4.0, 16.0).looking_at(Vec3::new(0.0, 1.6, -2.0), Vec3::Y),
        Msaa::Off, // soft particles read the prepass depth without MSAA
        DepthPrepass,
        NormalPrepass,
    ));
}

/// The drone circles over the ground (the torch follows it, as a child).
fn orbit(time: Res<Time>, mut drone: Query<&mut Transform, With<Drone>>) {
    for mut t in &mut drone {
        let a = time.elapsed_secs() * 0.5;
        t.translation = Vec3::new(5.0 * a.cos(), 2.6 + 0.4 * (a * 2.0).sin(), 3.0 * a.sin() - 1.0);
    }
}

/// What the check collects.
#[derive(Default)]
struct Load {
    frames: u32,
    /// Per emit type (sparks, dust): the fewest and the most dispatches recorded in a frame.
    min: [u32; 2],
    max: [u32; 2],
    /// Live particles at the end of the window (sparks).
    alive: u32,
    emits: u32,
}

impl Load {
    fn add(&mut self, d: [u32; 2]) {
        for (i, n) in d.into_iter().enumerate() {
            self.min[i] = if self.frames == 0 { n } else { self.min[i].min(n) };
            self.max[i] = self.max[i].max(n);
        }
        self.frames += 1;
    }

    fn steady(&self) -> bool {
        self.frames > 0 && self.min == self.max
    }
}

#[derive(Resource, Default)]
struct Script {
    /// Frames since the types started running (the script's clock); `None` while warming up.
    frame: Option<u32>,
    a: Load,
    b: Load,
    stop_frame: Option<u32>,
    saw_stopping: bool,
    finished_after: Option<u32>,
    blasts_started: u32,
    refused: u64,
    saturated_seen: bool,
    storm_over: bool,
    culled_ok: bool,
    frozen_ok: bool,
    blast_returned: bool,
    /// Most live particles of the blast's two emitters seen at once.
    blast_alive: [u32; 2],
    peak_dispatches: u32,
}

/// First frame of the low-load window, of the high-load one, and the end of the script.
const A: (u32, u32) = (8, 32);
const B: (u32, u32) = (32, 56);
const STOP_TORCH: u32 = 62;
const BLASTS: [u32; 2] = [66, 100];
const STORM: u32 = 76;
const END: u32 = 150;

/// Impacts per frame at frame `f` of the script.
fn impacts_per_frame(f: u32) -> u32 {
    if f < B.0 { 4 } else { 20 }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    mut vfx: VfxCommands,
    sets: Res<Sets>,
    diag: Res<ParticleDiagnostics>,
    mut script: ResMut<Script>,
    mut torch: Query<&mut VfxPlayer, With<StoppableTorch>>,
    mut ticks: Local<u32>,
) {
    *ticks += 1;
    if std::env::var("PRISM_IMPACTS_BENCH").is_ok() {
        script.frame = Some(script.frame.map_or(0, |f| f + 1));
        return;
    }
    // Warm-up: one spark per frame until the arenas run (the shaders compile meanwhile).
    let running = diag.get("impact_sparks").is_some_and(|t| t.dispatches > 0)
        && diag.get("torch_flame").is_some_and(|t| t.dispatches > 0);
    if script.frame.is_none() {
        vfx.emit(&IMPACT_SPARKS, Vec3::new(0.0, 0.1, 0.0), Vec3::Y, 1);
        if running {
            script.frame = Some(0);
        }
        return;
    }
    let f = script.frame.map_or(0, |f| f + 1);
    script.frame = Some(f);
    let n = std::env::var("PRISM_IMPACTS_BENCH").is_err().then(|| impacts_per_frame(f));
    // Impacts: ground (kind 0) and wall (kind 1), scattered by a hash of the frame.
    for i in 0..n.unwrap_or(0) {
        let r = |k: u32| hash(f.wrapping_mul(977).wrapping_add(i * 31 + k));
        let (pos, normal, kind) = if r(0) < 0.62 {
            (Vec3::new(-9.0 + 18.0 * r(1), 0.0, -5.0 + 9.0 * r(2)), Vec3::Y, 0)
        } else {
            (Vec3::new(-9.0 + 18.0 * r(1), 0.2 + 4.0 * r(2), -6.0), Vec3::Z, 1)
        };
        vfx.emit_user(&IMPACT_SPARKS, pos, normal, 12, kind);
        vfx.emit_user(&IMPACT_DUST, pos, normal, 1, kind);
    }
    if f >= A.0 && f < A.1 {
        script.a.emits += n.unwrap_or(0);
    } else if f >= B.0 && f < B.1 {
        script.b.emits += n.unwrap_or(0);
    }
    // One-shots.
    if n.is_some() && BLASTS.contains(&f) {
        script.blasts_started += 1;
        if f == BLASTS[0] {
            // Fire and forget: the entity despawns itself when the blast is over.
            vfx.play(sets.blast.clone(), Transform::from_xyz(-3.5, 0.3, 0.0)).insert(Blast);
        } else {
            // The same, bigger: the instance's parameters scale the debris speed (the first) and the
            // size of the fire (the second).
            commands.spawn((
                VfxPlayer::new(sets.big_blast.clone())
                    .with_params([
                        Vec4::new(11.0, 0.0, 0.0, 0.0),
                        Vec4::ZERO,
                        Vec4::ZERO,
                        Vec4::ZERO,
                    ])
                    .despawn_when_finished(),
                Transform::from_xyz(2.0, 0.3, -1.5),
                Blast,
            ));
        }
    }
    // More instances than the type has room for.
    if n.is_some() && f == STORM {
        for i in 0..24 {
            vfx.play(sets.confetti.clone(), Transform::from_xyz(-6.0 + 0.5 * i as f32, 1.0, 3.0))
                .insert(Confetti);
        }
    }
    // The torch stops, gracefully.
    if n.is_some() && f == STOP_TORCH {
        for mut p in &mut torch {
            p.stop(StopMode::Graceful);
        }
        script.stop_frame = Some(f);
    }
}

/// The benchmark: 5 one-shots per frame, with the arena or with `ParticleEffect`s (the v1 path).
#[allow(clippy::too_many_arguments)]
fn bench(
    mut commands: Commands,
    mut vfx: VfxCommands,
    time: Res<Time>,
    sets: Res<Sets>,
    script: Res<Script>,
    mut sparks: ResMut<Assets<ImpactSpark>>,
    mut mats: ResMut<Assets<Spark>>,
    mut gpu: GpuAssets,
    mut v1: Local<Option<Handle<ImpactSpark>>>,
    mut lifetimes: Query<(Entity, &mut Lifetime)>,
) {
    let Ok(mode) = std::env::var("PRISM_IMPACTS_BENCH") else {
        return;
    };
    let Some(f) = script.frame else { return };
    for (e, mut l) in &mut lifetimes {
        if l.0.tick(time.delta()).is_finished() {
            commands.entity(e).despawn();
        }
    }
    let per_frame =
        std::env::var("PRISM_IMPACTS_PER_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let every: u32 =
        std::env::var("PRISM_IMPACTS_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    for i in 0..per_frame * u32::from(f % every == 0) {
        let at = Vec3::new(-8.0 + 16.0 * hash(f * 13 + i), 0.5, -4.0 + 6.0 * hash(f * 17 + i));
        if mode == "v1" {
            #[allow(deprecated)]
            {
                let module = v1
                    .get_or_insert_with(|| {
                        sparks.add(ImpactSpark { speed: 6.0, gravity: 9.8, heat: heat() })
                    })
                    .clone();
                let render = ParticleRender::billboard(
                    mats.add(Spark { intensity: 1.0, instances: gpu.buffer_uninit(1) }),
                );
                commands.spawn((
                    ParticleEffect::new(module)
                        .burst(48)
                        .render(render)
                        .sort(ParticleSort::BackToFront),
                    Transform::from_translation(at),
                    Lifetime(Timer::from_seconds(0.75, TimerMode::Once)),
                ));
            }
        } else {
            vfx.play(sets.bench.clone(), Transform::from_translation(at));
        }
    }
}

/// Reads the numbers each frame and sets the verdict.
#[allow(clippy::too_many_arguments)]
fn verify(
    diag: Res<ParticleDiagnostics>,
    mut script: ResMut<Script>,
    mut check: ResMut<ExampleCheck>,
    players: Query<&VfxPlayer>,
    effects: Query<(), With<Lifetime>>,
    torch: Query<&VfxPlayer, With<StoppableTorch>>,
    blasts: Query<(), With<Blast>>,
    confetti: Query<(), With<Confetti>>,
    graph: Res<PrismGraph>,
) {
    if let Ok(mode) = std::env::var("PRISM_IMPACTS_BENCH") {
        let n = players.iter().count() + effects.iter().count();
        let d = diag.dispatches;
        script.peak_dispatches = script.peak_dispatches.max(d);
        check.set(
            true,
            format!(
                "bench `{mode}`: {n} live one-shots, {d} dispatches in this frame (peak {})",
                script.peak_dispatches
            ),
        );
        return;
    }
    let Some(f) = script.frame else {
        check.set(false, "waiting for the arenas to run");
        return;
    };
    let dispatches = |name: &str| diag.get(name).map_or(0, |t| t.dispatches);
    let d = [dispatches("impact_sparks"), dispatches("impact_dust")];
    if (A.0..A.1).contains(&f) {
        script.a.add(d);
        script.a.alive = diag.get("impact_sparks").map_or(0, |t| t.alive);
    } else if (B.0..B.1).contains(&f) {
        script.b.add(d);
        script.b.alive = diag.get("impact_sparks").map_or(0, |t| t.alive);
    }
    script.peak_dispatches = script.peak_dispatches.max(diag.dispatches);
    // The saturated type.
    if let Some(c) = diag.get("confetti")
        && c.saturated
        && c.refused >= 16
    {
        script.saturated_seen = true;
        script.refused = c.refused;
    }
    // The refused players are `Finished` at once and despawn themselves: nothing of the storm
    // is left once the 8 that fit have played out.
    if f > STORM + 60 && confetti.iter().next().is_none() {
        script.storm_over = true;
    }
    // The graceful stop: Stopping, later Finished, and the entity is gone.
    if let Some(stop) = script.stop_frame {
        match torch.single() {
            Ok(p) if p.state() == VfxState::Stopping => script.saw_stopping = true,
            Ok(_) => {}
            Err(_) if script.finished_after.is_none() && f > stop => {
                script.finished_after = Some(f - stop)
            }
            Err(_) => {}
        }
    }
    // Culled instances: alive but not drawn; frozen: nothing spawned.
    if let Some(s) = diag.get("ambient_sim")
        && s.culled == 1
        && s.alive > 20
        && s.drawn == 0
    {
        script.culled_ok = true;
    }
    if let Some(s) = diag.get("ambient_frozen")
        && f > 40
        && s.culled == 1
        && s.alive == 0
    {
        script.frozen_ok = true;
    }
    for (i, name) in ["blast_fire", "blast_debris"].into_iter().enumerate() {
        script.blast_alive[i] = script.blast_alive[i].max(diag.get(name).map_or(0, |t| t.alive));
    }
    // The blasts are over and gave their slices back.
    if script.blasts_started == 2
        && blasts.iter().next().is_none()
        && diag.get("blast_fire").is_some_and(|t| t.instances == 0 && t.slices_used == 0)
    {
        script.blast_returned = true;
    }
    let s = &*script;
    let const_a = s.a.steady() && s.b.steady() && s.a.min == s.b.min;
    let grew = s.b.emits >= 4 * s.a.emits.max(1) && s.b.alive > 2 * s.a.alive.max(1);
    let stopped_gracefully = s.saw_stopping && s.finished_after.is_some_and(|n| n >= 12);
    let done = f >= END;
    let ok = done
        && const_a
        && grew
        && s.saturated_seen
        && s.storm_over
        && stopped_gracefully
        && s.culled_ok
        && s.frozen_ok
        && s.blast_returned
        && s.blast_alive[0] >= 28
        && s.blast_alive[1] >= 90
        && !graph.has_errors();
    check.set(
        ok,
        format!(
            "script frame {f} (complete from {END}): dispatches per frame sparks/dust {:?}..{:?} at {} impacts/s vs {:?}..{:?} \
             at {} (live sparks {} vs {}); confetti refused {} (saturated: {}), storm over (every player despawned): {}; \
             graceful stop: Stopping seen {}, finished {:?} frames later; culled not drawn: {}, frozen \
             spawns nothing: {}; blasts played ({}/{} particles at most) and returned their slices: {}; peak {} dispatches in a frame",
            s.a.min, s.a.max, 60 * impacts_per_frame(A.0), s.b.min, s.b.max, 60 * impacts_per_frame(B.0),
            s.a.alive, s.b.alive, s.refused, s.saturated_seen, s.storm_over, s.saw_stopping,
            s.finished_after, s.culled_ok, s.frozen_ok, s.blast_alive[0], s.blast_alive[1], s.blast_returned, s.peak_dispatches,
        ),
    );
}
