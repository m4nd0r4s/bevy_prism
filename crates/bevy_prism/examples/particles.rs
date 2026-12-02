//! 1 million particles on the GPU, sorted back to front and colliding with the Bevy scene
//! through the prepass depth (Phase 2 acceptance demo), written on top of `prism_particles` and
//! `prism_vfx`.
//!
//! The effect is a WESL module (`assets/vfx/fountain.wesl`: `spawn()` and `update()`, built from
//! the block library: `shape::cone`, `forces::{gravity, drag}`, and a `#[gradient]` of the speed
//! and a `#[curve]` of the life), an `Emitter` (`Spawn::rate`) and a `VfxPlayer` playing it; the
//! emitter type's arena does the rest every frame: spawns into free slots, `update()`, per-camera
//! collision with the prepass depth/normal (`collide = Depth`), `Compact` of the live ones,
//! `RadixSort` (`ParticleSort::BackToFront`), indirect arguments and the instances, drawn by the
//! `Spark` `SurfaceMaterial` (`assets/materials/vfx_spark.wesl`, billboards). The fountain fills
//! its whole 1M budget on purpose: `ParticleDiagnostics` reports the type as saturated (spawns
//! found no free slot), which here is the point of the example.
//!
//! Check (`PRISM_EXIT_AFTER`): the type's counters (`Emitter::with_stats`) — no inversions in
//! draw order, no particle tunneling through the floor the camera sees, and a plausible live
//! count.
//!
//!   cargo run -p bevy_prism --example particles --release
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example particles   # exits and prints PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use std::time::Duration;

use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::particles::{Bounds, ParticleCurve, ParticleGradient, Spawn};
use bevy_prism::prelude::*;

const N: u32 = 1 << 20;

static FOUNTAIN: EmitterType = EmitterType::new("fountain");

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/fountain.wesl", capacity = 1_048_576, collide = Depth)]
struct Fountain {
    #[param]
    gravity: f32,
    /// Color by speed (0 = at rest, 1 = 10 m/s): cool blue to hot orange; a = base opacity.
    #[gradient]
    by_speed: ParticleGradient,
    /// Opacity multiplier over the life.
    #[curve]
    fade: ParticleCurve<f32>,
}

/// Particle billboards (also used by the `vfx` example).
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/vfx_spark.wesl",
    model = Unlit,
    blend = AlphaBlend,
    prepass = false,
    shadows = false,
    depth_write = false
)]
struct Spark {
    #[param]
    intensity: f32,
    #[storage(read)]
    instances: GpuBuffer<InstanceTransform>,
}

impl ParticleMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }
}

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: the fountain fills (and the frames counted)
    // at the same frame at 60 or 240 fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_vfx_module::<Fountain>()
        .add_surface_material::<Spark>()
        .add_systems(Startup, (setup, scene))
        .add_systems(Update, verify)
        .run()
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut effects: ResMut<Assets<Fountain>>,
    mut sparks: ResMut<Assets<Spark>>,
) {
    let spark = sparks.add(Spark { intensity: 1.0, instances: gpu.buffer_uninit(1) });
    let fountain = Fountain {
        gravity: 9.8,
        by_speed: ParticleGradient::keys([
            (0.0, LinearRgba::new(0.15, 0.45, 1.0, 0.45)),
            (0.5, LinearRgba::new(0.6, 0.55, 0.7, 0.45)),
            (1.0, LinearRgba::new(1.0, 0.55, 0.15, 0.45)),
        ]),
        fade: ParticleCurve::keys([(0.0, 1.0), (0.6, 0.85), (1.0, 0.0)]),
    };
    let mut emitter = Emitter::new(effects.add(fountain))
        .spawn(Spawn::rate(400_000.0))
        .sort(ParticleSort::BackToFront)
        .collision(ParticleCollision { floor: Some(0.0), ..default() })
        .render(ParticleRender::billboard(spark))
        .with_stats();
    // `PRISM_PARTICLES_GPU_BOUNDS=1` measures the cost of the GPU bounds reduction on the 1M fountain
    // (compare the GPU time with and without).
    if std::env::var_os("PRISM_PARTICLES_GPU_BOUNDS").is_some() {
        emitter = emitter.bounds(Bounds::gpu(1.0));
    }
    types
        .define(&FOUNTAIN, emitter)
        .expect("the module is registered");
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(FOUNTAIN))),
        Transform::from_xyz(0.0, 0.3, 0.0),
    ));
}

/// The Bevy scene (`StandardMaterial`) the particles collide with through the depth.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = |c: Color, mats: &mut Assets<StandardMaterial>| {
        mats.add(StandardMaterial { base_color: c, perceptual_roughness: 0.8, ..default() })
    };
    let ground = mat(Color::srgb(0.22, 0.23, 0.26), &mut mats);
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(40.0, 40.0))),
        MeshMaterial3d(ground),
    ));
    let cube = meshes.add(Cuboid::from_length(1.4));
    let ball = meshes.add(Sphere::new(0.9).mesh().uv(32, 16));
    for (k, a) in (0..6).map(|k| (k, k as f32 / 6.0 * std::f32::consts::TAU)) {
        let pos = Vec3::new(a.cos() * 3.2, 0.0, a.sin() * 3.2);
        let color = Color::hsl(k as f32 * 60.0, 0.45, 0.45);
        let (mesh, y) = if k % 2 == 0 { (cube.clone(), 0.7) } else { (ball.clone(), 0.9) };
        let rot = Quat::from_rotation_y(a);
        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat(color, &mut mats)),
            Transform::from_translation(pos + Vec3::Y * y).with_rotation(rot),
        ));
    }
    commands.spawn((
        DirectionalLight { illuminance: 8000.0, ..default() },
        Transform::from_xyz(4.0, 10.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 9.0, 17.0).looking_at(Vec3::new(0.0, 1.2, 0.0), Vec3::Y),
        Msaa::Off, // a multisampled prepass depth/normal is no use for collision
        DepthPrepass,
        NormalPrepass,
    ));
}

#[derive(Default)]
struct Seen {
    frames: u32,
    last: u64,
    max_tunnel: u32,
    max_inversions: u32,
    min_alive: u32,
    max_alive: u32,
}

/// Check: 0 inversions in draw order, (almost) no live particle tunneling through the visible
/// floor (tolerance of 10 per frame; measured: 0) and a plausible live count.
fn verify(
    types: Res<ParticleTypes>,
    graph: Res<PrismGraph>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Seen>,
) {
    let Some(stats) = types.counters(&FOUNTAIN) else {
        return;
    };
    if stats.updates == s.last || stats.alive < N / 2 {
        return; // nothing new, or the fountain still filling up
    }
    s.last = stats.updates;
    if s.frames == 0 {
        s.min_alive = stats.alive;
    }
    s.frames += 1;
    s.max_tunnel = s.max_tunnel.max(stats.tunnel);
    s.max_inversions = s.max_inversions.max(stats.inversions);
    s.min_alive = s.min_alive.min(stats.alive);
    s.max_alive = s.max_alive.max(stats.alive);
    window.title = format!("Prism particles: {} alive of {N}", stats.alive);
    let ok = s.frames >= 30
        && s.max_inversions == 0
        && s.max_tunnel <= 10
        && s.max_alive <= N
        && !graph.has_errors();
    check.set(
        ok,
        format!(
            "{} frames: alive {}..{} of {N}; inversions in draw order: {}; crossed the visible \
             floor: max {} per frame",
            s.frames, s.min_alive, s.max_alive, s.max_inversions, s.max_tunnel
        ),
    );
}
