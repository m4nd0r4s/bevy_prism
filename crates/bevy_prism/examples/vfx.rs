//! Particles with `prism_vfx` (Phase 5): fireworks with a sub-emitter and sparks that
//! bounce off the scene through the prepass depth.
//!
//! - `Rocket` (`assets/vfx/rocket.wesl`): rockets that rise and die;
//! - `Burst` (`assets/vfx/burst.wesl`): `on_death_of(rockets, 160)` — 160 colored sparks
//!   spawn where each rocket dies, in the same frame, fall and bounce (`collide = Depth`);
//! - `Sparks` (`assets/vfx/sparks.wesl`): a grinder throwing sparks against the blocks.
//!
//! All drawn by the `Spark` `SurfaceMaterial` (billboards, `assets/materials/vfx_spark.wesl`)
//! and sorted back to front on the GPU.
//!
//! Check (`PRISM_EXIT_AFTER`), via each effect's counters (`with_stats`), the §5.3 checks
//! of Phase 5 in a windowed scene: spawns of the rate emitters = rate × time (the ones requested
//! by the CPU up to the frame read, `VfxRuntime`), live rockets = spawned − dead (each one dies
//! at the end of its life), no inversions in draw order, no spark tunneling through the floor the
//! camera sees, a plausible live spark count and an exact sub-emitter (explosion spawns = 160 ×
//! rocket deaths).
//!
//!   cargo run -p bevy_prism --example vfx --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx   # exits and prints PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use std::time::Duration;

use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::prelude::*;
use bevy_prism::vfx::VfxRuntime;

/// Sparks per rocket.
const PER_ROCKET: u32 = 160;

#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/rocket.wesl", capacity = 256)]
struct Rocket {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
}

#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/burst.wesl", capacity = 65_536, collide = Depth)]
struct Burst {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[param]
    drag: f32,
}

#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
}

/// Particle billboards (the same material as the `particles` example).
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

impl VfxMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }
}

#[derive(Component)]
enum Role {
    Rockets,
    Explosions,
    Grinder,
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
    .add_surface_material::<Spark>()
    .add_systems(Startup, (setup, scene))
    .add_systems(Update, verify)
    .run()
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut sparks: ResMut<Assets<Spark>>,
    mut rockets: ResMut<Assets<Rocket>>,
    mut bursts: ResMut<Assets<Burst>>,
    mut grinders: ResMut<Assets<Sparks>>,
) {
    let mut material = |intensity: f32| {
        VfxRender::billboard(sparks.add(Spark { intensity, instances: gpu.buffer_uninit(1) }))
    };
    let floor = VfxCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() };
    let parent = commands
        .spawn((
            ParticleEffect::new(rockets.add(Rocket { speed: 8.5, gravity: 4.0 }))
                .spawn_rate(2.5)
                .render(material(1.2))
                .sort(VfxSort::BackToFront)
                .with_stats(),
            Transform::from_xyz(0.0, 0.2, -3.0),
            Role::Rockets,
        ))
        .id();
    commands.spawn((
        ParticleEffect::new(bursts.add(Burst { speed: 5.5, gravity: 6.0, drag: 0.6 }))
            .on_death_of(parent, PER_ROCKET)
            .render(material(1.4))
            .sort(VfxSort::BackToFront)
            .collision(floor)
            .with_stats(),
        Role::Explosions,
    ));
    commands.spawn((
        ParticleEffect::new(grinders.add(Sparks { speed: 9.0, gravity: 9.8 }))
            .spawn_rate(6_000.0)
            .render(material(1.0))
            .sort(VfxSort::BackToFront)
            .collision(floor)
            .with_stats(),
        Transform::from_xyz(-6.0, 1.2, 1.5),
        Role::Grinder,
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
    deaths: u32,
    exact: Option<bool>,
    /// Largest |spawned − requested| of the rate emitters, and the number of reads checked.
    spawn_err: i64,
    spawn_checked: u32,
    /// Live rockets = spawned − dead in every read.
    conserved: Option<bool>,
}

/// Check via the counters of the three effects.
fn verify(
    effects: Query<(&ParticleEffectStats, &Role, &VfxRuntime)>,
    graph: Res<PrismGraph>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Seen>,
    mut last: Local<u64>,
) {
    let get = |r: fn(&Role) -> bool| effects.iter().find(|(_, role, _)| r(role)).map(|(s, ..)| *s);
    let (Some(rockets), Some(bursts), Some(grinder)) = (
        get(|r| matches!(r, Role::Rockets)),
        get(|r| matches!(r, Role::Explosions)),
        get(|r| matches!(r, Role::Grinder)),
    ) else {
        return;
    };
    if grinder.updates == *last || grinder.updates == 0 {
        return;
    }
    *last = grinder.updates;
    s.reads += 1;
    for e in [&rockets, &bursts, &grinder] {
        s.max_inversions = s.max_inversions.max(e.inversions);
    }
    s.max_tunnel = s.max_tunnel.max(bursts.tunnel).max(grinder.tunnel);
    s.max_grinder = s.max_grinder.max(grinder.alive);
    s.max_burst = s.max_burst.max(bursts.alive);
    // Rate × time: spawned (GPU) = requested by the CPU up to the frame read, for both rate
    // emitters.
    for (stats, role, rt) in &effects {
        if matches!(role, Role::Explosions) {
            continue;
        }
        if let Some(want) = rt.spawned_until(stats.frame) {
            s.spawn_err = s.spawn_err.max((i64::from(stats.born) - want as i64).abs());
            s.spawn_checked += 1;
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
        && s.spawn_err == 0
        && s.conserved == Some(true)
        && s.max_inversions == 0
        && s.max_tunnel <= 10
        && s.max_grinder > 1000
        && s.max_burst > 0
        && s.exact == Some(true)
        && !graph.has_errors();
    check.set(
        ok,
        format!(
            "{} reads: spawned − requested (rate × time) max {} over {} checks; live rockets \
             = spawned − dead: {:?}; inversions {}; crossed the floor: max {}; live sparks \
             up to {}; explosions: {} rockets dead, spawns = {PER_ROCKET} × deaths: \
             {:?} (up to {} alive)",
            s.reads,
            s.spawn_err,
            s.spawn_checked,
            s.conserved,
            s.max_inversions,
            s.max_tunnel,
            s.max_grinder,
            s.deaths,
            s.exact,
            s.max_burst
        ),
    );
}
