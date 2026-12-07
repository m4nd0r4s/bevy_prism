//! World (VFX session V5): a swarm of 4096 agents with the neighbours grid, as an entity component
//! with no `Vfx` and no `VfxPlayer` (proposal §2.10), steered by force fields and held out of an
//! obstacle by an analytic collider. Original procedural art.
//!
//! - **The emitter is a component**: `commands.spawn((ParticleEmitter::new(Emitter::new(swarm)
//!   .spawn(Spawn::burst(4096)).render(ParticleRender::mesh(..))), Transform))`. The module says
//!   `immortal` (no ageing), `neighbors(radius = 1.4)`, `fields` and `collide = Colliders`.
//! - **Neighbours** (`assets/vfx/swarm_agents.wesl`): `update()` walks the agents within 1.4 m with
//!   `neighbors(pos, radius, in.slot)` / `next_neighbor(&it)` and applies separation, alignment and
//!   cohesion. The grid is a counting sort into cells, rebuilt every frame (about ten dispatches),
//!   read from a snapshot, so the result does not depend on the order of the GPU's threads.
//! - **Force fields**: the flock is attracted to an orb that circles the obstacle (a moving
//!   `ForceField::attractor`) and repelled by a `ForceField::repeller` around the obstacle; the module
//!   reads both with `wind(pos, vel, time)`.
//! - **A collider** (`ParticleCollider::sphere`) is the hard guarantee: agents bounce off it.
//!
//! Look (prism-cdw.16): a teal twilight with stars, a glossy slate floor (`support/look.rs`), fog.
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step), reading the particles back:
//! 1. **neighbours are found**: the mean number of neighbours an agent sees (its `seen` attribute);
//! 2. **no agent is inside the sphere**, at three moments, while agents do come close to it;
//! 3. **a timing**: with `PRISM_GPU_TIMINGS`-style timestamps, the GPU time per frame of the whole
//!    swarm (grid, update, world pass, draw) stays under the budget (skipped, and said, when the
//!    device has no timestamp queries).
//!
//!   cargo run -p bevy_prism --example swarm --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example swarm   # exits and prints PASS
use std::time::Duration;

use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, RecordPreset, fixed_step_under_check,
};
use bevy_prism::particles::types::ParticleCore;
use bevy_prism::particles::{Collide, ParticleEmitterState, Spawn};
use bevy_prism::prelude::*;

#[path = "support/look.rs"]
mod look;

/// An agent: a standard particle plus the way it faces and how many neighbours it sees.
#[derive(ParticleLayout, Clone, Copy)]
struct Agent {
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
    /// The mesh renderer turns the mesh's +Y to this.
    #[particle(axis)]
    axis: Vec3,
    /// Neighbours seen in the last update.
    seen: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    layout = Agent,
    shader = "vfx/swarm_agents.wesl",
    capacity = 4096,
    immortal,
    fields,
    collide = Colliders,
    neighbors(radius = 1.4, dim = 32)
)]
struct Swarm {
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
    spawn_radius: f32,
}

const FRAME: f32 = 1.0 / 60.0;
const OBSTACLE: Vec3 = Vec3::new(0.0, 3.0, 0.0);
const OBSTACLE_RADIUS: f32 = 2.4;
/// The agents' radius for the collider.
const AGENT_RADIUS: f32 = 0.12;
const GPU_BUDGET_MS: f64 = 3.0;

#[derive(Component)]
struct Orb;

#[derive(Resource, Default)]
struct Script {
    frame: u32,
    /// Per read: agents inside the obstacle, within 1 m of its surface, mean neighbours seen.
    reads: Vec<(u32, u32, u32, f32)>,
    gpu_ms: Vec<f64>,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — swarm (neighbours grid, force fields, collider)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.015, 0.03, 0.045)))
    .insert_resource(PrismTimingSettings {
        enabled: std::env::var("PRISM_EXIT_AFTER").is_ok(),
        diagnostics: false,
    })
    .init_resource::<Script>()
    .add_vfx_module::<Swarm>()
    .add_systems(Startup, setup)
    .add_surface_material::<look::SkyDome>()
    .add_surface_material::<look::Ground>()
    .add_systems(Update, (drive, read_back, verify).chain())
    .add_systems(Update, look::sky_follow)
    .insert_resource(record_preset())
    .run()
}

fn orb_at(t: f32) -> Vec3 {
    // A tilted loop around the obstacle, 7 to 9 m from it.
    let a = 0.9 * t;
    OBSTACLE + Vec3::new(8.0 * a.cos(), 2.5 * (1.7 * a).sin(), 6.0 * a.sin() * 1.2)
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut swarms: ResMut<Assets<Swarm>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut std_mat: ResMut<Assets<StdParticleMaterial>>,
    mut grounds: ResMut<Assets<look::Ground>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    // The look: a teal twilight with stars, and a glossy slate floor under the flock.
    look::spawn_sky(
        &mut commands,
        &mut meshes,
        &mut skies,
        look::SkyDome::backdrop(
            LinearRgba::rgb(0.03, 0.14, 0.18),
            LinearRgba::rgb(0.002, 0.009, 0.03),
            LinearRgba::rgb(0.3, 0.8, 1.0),
            Vec3::new(0.25, 0.14, -0.95),
            0.8,
            0.35,
        ),
    );
    let floor = look::spawn_ground(
        &mut commands,
        &mut meshes,
        &mut grounds,
        look::Ground::paving(
            LinearRgba::rgb(0.012, 0.03, 0.04),
            LinearRgba::rgb(0.025, 0.05, 0.06),
            0.35,
            0.55,
        ),
        240.0,
    );
    commands.entity(floor).insert(Transform::from_xyz(0.0, -3.0, 0.0));
    let material =
        std_mat.add(StdParticleMaterial::default().with_lighting(ParticleLighting::Lit {
            ambient: LinearRgba::gray(0.55),
            light: 0.9,
            wrap: 0.3,
            normal: ParticleNormal::Quad,
        }));
    let dart = meshes.add(Cone { radius: 0.3, height: 1.0 });
    let swarm = swarms.add(Swarm {
        radius: 1.4,
        separation: 4.5,
        alignment: 1.6,
        cohesion: 0.2,
        min_speed: 3.0,
        max_speed: 6.5,
        spawn_radius: 6.0,
    });
    // The flock is one entity: an emitter component and a transform.
    commands.spawn((
        ParticleEmitter::new(
            Emitter::new(swarm)
                .capacity(4096)
                .spawn(Spawn::burst(4096))
                .collision(ParticleCollision {
                    bounce: 0.4,
                    friction: 0.2,
                    radius: AGENT_RADIUS,
                    ..default()
                })
                .collide([Collide::Colliders])
                .render(ParticleRender::mesh(dart, material))
                .with_stats(),
        ),
        Transform::from_xyz(-9.0, 4.0, 3.0),
    ));
    // The obstacle: a collider the agents bounce off, and a repeller that makes them flow around it.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(OBSTACLE_RADIUS).mesh().uv(64, 32))),
        MeshMaterial3d(mats.add(StandardMaterial {
            base_color: Color::srgb(0.16, 0.17, 0.2),
            perceptual_roughness: 0.85,
            ..default()
        })),
        Transform::from_translation(OBSTACLE),
        ParticleCollider::sphere(OBSTACLE_RADIUS),
        ForceField::repeller(28.0)
            .within(OBSTACLE_RADIUS + 3.0)
            .inner(OBSTACLE_RADIUS)
            .falloff(Falloff::Smooth),
    ));
    // The orb the flock chases: an attractor that moves.
    commands.spawn((
        Orb,
        Mesh3d(meshes.add(Sphere::new(0.35))),
        MeshMaterial3d(mats.add(StandardMaterial {
            base_color: Color::BLACK,
            emissive: LinearRgba::new(4.0, 7.0, 9.0, 1.0),
            ..default()
        })),
        Transform::from_translation(orb_at(0.0)),
        ForceField::attractor(14.0).within(60.0).falloff(Falloff::None),
        PointLight {
            intensity: 400_000.0,
            color: Color::srgb(0.6, 0.85, 1.0),
            range: 30.0,
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight { illuminance: 3500.0, color: Color::srgb(0.9, 0.95, 1.0), ..default() },
        Transform::from_xyz(5.0, 12.0, 8.0).looking_at(OBSTACLE, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Msaa::Off,
        DistanceFog {
            color: Color::srgb(0.13, 0.36, 0.44),
            falloff: FogFalloff::Exponential { density: 0.011 },
            ..default()
        },
        Transform::from_xyz(0.0, 9.0, 27.0).looking_at(OBSTACLE + Vec3::Y * 0.5, Vec3::Y),
    ));
}

fn drive(time: Res<Time>, mut orb: Single<&mut Transform, With<Orb>>) {
    orb.translation = orb_at(time.elapsed_secs());
}

fn read_back(
    mut commands: Commands,
    mut script: ResMut<Script>,
    states: Query<&ParticleEmitterState>,
    types: Res<ParticleTypes>,
    timings: Res<PrismTimings>,
) {
    script.frame += 1;
    if script.frame > 100 && timings.supported == Some(true) && script.gpu_ms.len() < 100 {
        script.gpu_ms.push(timings.total_ms());
    }
    let Some(buffers) = states.iter().next().and_then(|s| types.buffers(&s.ty)) else { return };
    // The cold buffer holds `seen`; the hot one the positions: read both at the same frame.
    if [110, 140, 170].contains(&script.frame) {
        commands.readback(buffers.particles()).once().observe(
            |ev: On<GpuRead<ParticleCore>>, mut script: ResMut<Script>| {
                let (mut inside, mut near) = (0, 0);
                let mut live = 0;
                for p in ev.data().iter().filter(|p| p.life > 0.0) {
                    live += 1;
                    let d = p.pos.distance(OBSTACLE);
                    inside += u32::from(d < OBSTACLE_RADIUS + AGENT_RADIUS - 0.02);
                    near += u32::from(d < OBSTACLE_RADIUS + 1.0);
                }
                script.reads.push((inside, near, live, 0.0));
            },
        );
        commands.readback(&buffers.looks_as::<Agent>()).once().observe(
            |ev: On<GpuRead<AgentCold>>, mut script: ResMut<Script>| {
                let seen: Vec<f32> = ev.data().iter().map(|c| c.seen).collect();
                let mean = seen.iter().sum::<f32>() / seen.len().max(1) as f32;
                // Pairs up with the last hot read.
                if let Some(r) = script.reads.last_mut() {
                    r.3 = mean;
                }
            },
        );
    }
}

fn verify(script: Res<Script>, timings: Res<PrismTimings>, mut check: ResMut<ExampleCheck>) {
    if script.frame < 180 || script.reads.len() < 3 {
        return;
    }
    let inside: u32 = script.reads.iter().map(|r| r.0).sum();
    let near: u32 = script.reads.iter().map(|r| r.1).sum();
    let live = script.reads.iter().map(|r| r.2).min().unwrap_or(0);
    let mean_seen = script.reads.iter().map(|r| r.3).sum::<f32>() / script.reads.len() as f32;
    let neighbours_ok = live == 4096 && mean_seen > 3.0;
    let sphere_ok = inside == 0 && near > 0;
    let (timing_ok, timing) = if timings.supported == Some(true) && !script.gpu_ms.is_empty() {
        let ms = script.gpu_ms.iter().sum::<f64>() / script.gpu_ms.len() as f64;
        (ms < GPU_BUDGET_MS, format!("{ms:.2} ms GPU per frame (budget {GPU_BUDGET_MS} ms)"))
    } else {
        (true, "GPU timestamps unsupported on this device: timing not checked".to_string())
    };
    check.set(
        neighbours_ok && sphere_ok && timing_ok,
        format!(
            "{live} agents alive; mean neighbours seen {mean_seen:.1}; agents inside the sphere {inside}, \
             within 1 m of it {near} (summed over 3 reads); {timing}"
        ),
    );
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(8.0).warmup(2.0).xfade(1.5).bloom(0.2).orbit(
        Vec3::new(0.0, 3.5, 0.0),
        27.0,
        5.5,
        0.0,
        20.0,
    )
}
