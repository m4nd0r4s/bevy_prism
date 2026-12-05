//! Physarum: 4 million slime-mould agents draw glowing transport networks into a storage texture
//! that a surface material turns into relief, lit by a light that circles the dish. Original
//! procedural art; compute, storage textures, the GPU graph and a `SurfaceMaterial` in one scene.
//!
//! - **Agents** (`assets/shaders/physarum/agents.wesl`, 4M threads, two steps per frame): each one
//!   senses the trail ahead, left and right, turns toward the strongest, steps and deposits, into an
//!   `r32float` storage texture it reads and writes in the same pass.
//! - **Diffuse and decay** (`.../diffuse.wesl`, 2048² threads): a 3×3 blur, evaporation, the dish's
//!   wall and the food sources, from one texture into the other (ping-pong, spelled out as four
//!   jobs so the last write of the frame always lands in `A`).
//! - **The material** (`assets/materials/physarum_dish.wesl`): `#[storage_texture(read)]` on `A`.
//!   `vertex()` lifts the plate by the trail and `surface()` derives the normal from its gradient, so
//!   a moving light rakes across the veins; the emissive is a spectral ramp of the trail's strength.
//!   The GPU graph puts the last diffuse before the material in the same frame (the check proves it).
//! - **Food**: seven nodes the colony links up, one that roams, and the cursor: hold the left mouse
//!   button over the dish and the network reaches for it.
//!
//! Check (`PRISM_EXIT_AFTER=300`, fixed 1/60 s step): the trail's coverage (texels above a level, a
//! reduction in the diffuse kernel read with `CpuMirror`) grows as the colony spreads from its seed;
//! the material is a consumer of the last diffuse in the graph and no material reads a stale frame;
//! and the frame time (wall clock, with a loose budget: the work is on the GPU) stays bounded.
//!
//!   cargo run --release -p bevy_prism --example physarum
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example physarum   # exits and prints PASS
//!   PRISM_PHYSARUM_AGENTS=1000000 ...                                  # fewer agents
//!
//! Record the loop for the website: `scripts/record.sh physarum` (it runs the release build with
//! `PRISM_RECORD`; see `bevy_prism::example::record`).
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    fixed_step_under_check,
};
use bevy_prism::material::consumer::{MaterialConsumer, MaterialGraphReport};
use bevy_prism::prelude::*;

/// Side of the trail texture (texels).
const GRID: u32 = 2048;
/// World size of the plate (m) and the dish's radius as a fraction of it.
const PLANE: f32 = 20.0;
const DISH: f32 = 0.47;
const FOODS: usize = 16;
/// Simulation steps per rendered frame (the four jobs below are two of them).
const STEPS: u32 = 2;

#[gpu_type(module = "physarum::types", auto_pad)]
#[derive(Clone, Copy)]
struct Agent {
    pos: Vec2,
    angle: f32,
    heat: f32,
}

/// The simulation's parameters (a uniform shared by both kernels), packed as vec4s (a struct of
/// scalars would be padded to 16 bytes a member in a uniform).
#[gpu_type(module = "physarum::types", auto_pad, uniform)]
#[derive(Clone, Copy, Default)]
struct Sim {
    /// sensor angle (rad), sensor distance (texels), turn (rad), speed (texels per step).
    agent: Vec4,
    /// deposit, cap, decay (per step), diffuse (0..1).
    trail: Vec4,
    /// texture side, dish radius (texels), seed radius (texels), the level that counts as covered.
    world: Vec4,
    /// frame (the agents' random seed), number of foods.
    ids: UVec4,
}

#[derive(GpuType, Clone, Copy, PartialEq, Eq)]
#[gpu(module = "physarum::types")]
#[repr(u32)]
enum Pass {
    Seed,
    Move,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/physarum/agents.wesl")]
struct Agents {
    #[storage(read_write)]
    agents: GpuBuffer<Agent>,
    #[storage_texture(read_write, format = "r32float")]
    trail: GpuTexture,
    #[param]
    sim: Sim,
    #[variant]
    pass: Pass,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/physarum/diffuse.wesl")]
struct Diffuse {
    #[storage_texture(read, format = "r32float")]
    src: GpuTexture,
    #[storage_texture(write, format = "r32float")]
    dst: GpuTexture,
    #[storage(read)]
    foods: GpuBuffer<Vec4>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[param]
    sim: Sim,
    /// The last diffuse of the frame also measures the trail.
    #[variant]
    measure: bool,
}

/// The plate: reads the trail texture as a height field and an emissive ramp.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/physarum_dish.wesl", prepass = false, shadows = false)]
struct Dish {
    #[storage_texture(read, format = "r32float")]
    trail: GpuTexture,
    #[param]
    size: f32,
    #[param]
    plane: f32,
    /// Dish radius in plate units (0.5 = the plate's half width).
    #[param]
    dish: f32,
    /// Height of the relief (m).
    #[param]
    relief: f32,
    /// The strength at which the response is half.
    #[param]
    knee: f32,
    #[param]
    glow: f32,
}

/// The simulation's constants, kept in one place. `PRISM_PHYSARUM_PARAMS` overrides them, comma
/// separated: sensor angle, sensor distance, turn, speed, deposit, cap, decay, diffuse, seed
/// radius (fraction of the texture), cover level.
fn sim_params() -> Sim {
    let size = GRID as f32;
    let mut v = [0.45, 26.0, 0.2, 1.2, 0.01, 3.0, 0.96, 0.2, 0.1, 0.05];
    if let Ok(text) = std::env::var("PRISM_PHYSARUM_PARAMS") {
        for (slot, x) in v.iter_mut().zip(text.split(',')) {
            if let Ok(x) = x.trim().parse() {
                *slot = x;
            }
        }
    }
    Sim {
        agent: Vec4::new(v[0], v[1], v[2], v[3]),
        trail: Vec4::new(v[4], v[5], v[6], v[7]),
        world: Vec4::new(size, size * DISH, size * v[8], v[9]),
        ids: UVec4::new(0, FOODS as u32, 0, 0),
        ..default()
    }
}

#[derive(Resource)]
struct Colony {
    foods: GpuBuffer<Vec4>,
    agents: u32,
}

#[derive(Component)]
struct Orbiter {
    radius: f32,
    height: f32,
    phase: f32,
    turns: f32,
}

/// The loop of the website video: the camera sways and the lights make one turn per loop.
const LOOP_SECS: f32 = 8.0;

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism: physarum".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(RecordPreset::new(LOOP_SECS).warmup(16.0).xfade(1.5).orbit(
        Vec3::new(0.0, 0.0, 1.6),
        13.4,
        10.2,
        0.0,
        10.0,
    ))
    .insert_resource(ClearColor(Color::srgb(0.004, 0.005, 0.012)))
    .add_kernel::<Agents>()
    .add_kernel::<Diffuse>()
    .add_surface_material::<Dish>()
    .add_systems(Startup, setup)
    .add_systems(Update, (drive, orbit_lights, verify))
    .run()
}

fn agent_count() -> u32 {
    std::env::var("PRISM_PHYSARUM_AGENTS").ok().and_then(|v| v.parse().ok()).unwrap_or(4_000_000)
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut dishes: ResMut<Assets<Dish>>,
) {
    let n = agent_count();
    let a = gpu.storage_texture_2d((GRID, GRID), TextureFormat::R32Float);
    let b = gpu.storage_texture_2d((GRID, GRID), TextureFormat::R32Float);
    let agents = gpu.buffer_uninit::<Agent>(n as u64);
    let foods = gpu.buffer(vec![Vec4::ZERO; FOODS]);
    let stats = gpu.buffer(vec![0u32; 2]);
    let sim = sim_params();

    let mover = |trail: &GpuTexture, pass| Agents {
        agents: agents.clone(),
        trail: trail.clone(),
        sim,
        pass,
    };
    let diffuse = |src: &GpuTexture, dst: &GpuTexture, measure| Diffuse {
        src: src.clone(),
        dst: dst.clone(),
        foods: foods.clone(),
        stats: stats.clone(),
        sim,
        measure,
    };
    // The seed runs once, before the first step.
    commands.spawn((
        mover(&a, Pass::Seed),
        Dispatch::per_element(&agents),
        RunOnce,
        GpuLabel::new("agents_seed"),
    ));
    // Two steps a frame, in this order: agents(A) → diffuse A→B → agents(B) → diffuse B→A. The last
    // write of the frame is to A, which is what the material reads.
    commands.spawn((
        mover(&a, Pass::Move),
        Dispatch::per_element(&agents),
        GpuLabel::new("agents_a"),
    ));
    commands.spawn((
        diffuse(&a, &b, false),
        Dispatch::per_pixel(&b),
        GpuLabel::new("diffuse_ab"),
        GpuOrder::after("agents_a"),
    ));
    commands.spawn((
        mover(&b, Pass::Move),
        Dispatch::per_element(&agents),
        GpuLabel::new("agents_b"),
        GpuOrder::after("diffuse_ab"),
    ));
    commands.spawn((
        diffuse(&b, &a, true),
        Dispatch::per_pixel(&a),
        GpuLabel::new("diffuse_ba"),
        GpuOrder::after("agents_b"),
    ));
    commands.spawn(CpuMirror::new(&stats));
    commands.insert_resource(Colony { foods, agents: n });

    // The plate.
    let plate = Plane3d::default().mesh().size(PLANE, PLANE).subdivisions(767).build();
    let dish = dishes.add(Dish {
        trail: a.clone(),
        size: GRID as f32,
        plane: PLANE,
        dish: DISH,
        relief: 0.25,
        knee: 2.0,
        glow: 3.0,
    });
    commands.spawn((Mesh3d(meshes.add(plate)), MeshMaterial3d(dish)));

    // Lights: an amber one that rakes across the relief and a cyan one on the other side.
    commands.spawn((
        PointLight {
            color: Color::srgb(1.0, 0.72, 0.38),
            intensity: 1_400_000.0,
            range: 60.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(5.0, 2.4, 0.0),
        Orbiter { radius: 6.2, height: 2.4, phase: 0.0, turns: 1.0 },
    ));
    commands.spawn((
        PointLight {
            color: Color::srgb(0.35, 0.65, 1.0),
            intensity: 700_000.0,
            range: 60.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(-5.0, 3.0, 0.0),
        Orbiter { radius: 7.5, height: 3.2, phase: std::f32::consts::PI, turns: 1.0 },
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Hdr,
        Bloom { intensity: 0.22, ..Bloom::NATURAL },
        Tonemapping::TonyMcMapface,
        Msaa::Off,
        Transform::from_xyz(0.0, 10.2, 15.0).looking_at(Vec3::new(0.0, 0.0, 1.6), Vec3::Y),
    ));
}

/// The lights circle the dish once per loop.
fn orbit_lights(time: Res<Time>, mut lights: Query<(&mut Transform, &Orbiter)>) {
    let t = time.elapsed_secs() / LOOP_SECS;
    for (mut tf, o) in &mut lights {
        let a = o.phase + std::f32::consts::TAU * o.turns * t;
        tf.translation = Vec3::new(a.cos() * o.radius, o.height, a.sin() * o.radius);
    }
}

/// Texel coordinates of a point of the plate.
fn to_texel(x: f32, z: f32) -> Vec2 {
    Vec2::new(x / PLANE + 0.5, z / PLANE + 0.5) * GRID as f32
}

/// Per frame: the sims' frame number (the agents' random seed) and the food sources.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut gpu: GpuAssets,
    colony: Res<Colony>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut agents: Query<&mut Agents>,
    mut diffuses: Query<&mut Diffuse>,
    buttons: Res<ButtonInput<MouseButton>>,
    caps: Res<ExampleCaptures>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
) {
    *frame += 1;
    // Distinct seeds for each of the frame's two steps.
    for (i, mut k) in agents.iter_mut().enumerate() {
        k.sim.ids.x = *frame * STEPS + i as u32;
    }
    for mut k in &mut diffuses {
        k.sim.ids.x = *frame * STEPS;
    }
    let c = GRID as f32 * 0.5;
    let s = GRID as f32 / 2048.0;
    let mut foods = vec![Vec4::ZERO; FOODS];
    // Seven fixed nodes, irregularly placed, that the colony connects.
    let nodes = [
        (0.55, 20.0f32),
        (0.62, 85.0),
        (0.48, 140.0),
        (0.6, 205.0),
        (0.5, 265.0),
        (0.66, 320.0),
        (0.12, 40.0),
    ];
    for (i, (r, deg)) in nodes.into_iter().enumerate() {
        let a = deg.to_radians();
        let p = Vec2::splat(c) + Vec2::new(a.cos(), a.sin()) * r * GRID as f32 * DISH;
        foods[i] = Vec4::new(p.x, p.y, 26.0 * s, 3.2);
    }
    // One that roams along a Lissajous path, once per loop.
    let t = time.elapsed_secs() / LOOP_SECS * std::f32::consts::TAU;
    let roam = Vec2::splat(c) + Vec2::new(t.cos(), (2.0 * t + 0.6).sin()) * GRID as f32 * 0.3;
    foods[7] = Vec4::new(roam.x, roam.y, 22.0 * s, 2.6);
    // The cursor: hold the left button over the dish (window mode only).
    if !caps.is_offscreen()
        && buttons.pressed(MouseButton::Left)
        && let Some(cursor) = window.cursor_position()
        && let Ok(ray) = camera.0.viewport_to_world(camera.1, cursor)
        && let Some(d) = ray.intersect_plane(Vec3::ZERO, InfinitePlane3d::new(Vec3::Y))
    {
        let hit = ray.get_point(d);
        let p = to_texel(hit.x, hit.z);
        foods[8] = Vec4::new(p.x, p.y, 30.0 * s, 4.0);
    }
    gpu.write_range(&colony.foods, 0, &foods);
}

#[derive(Default)]
struct Stats {
    early: Option<(u32, u32)>,
    frames: u32,
    ms_sum: f64,
    ms_max: f64,
}

/// Check: the colony spreads (coverage grows), the material reads the frame's own trail (graph),
/// and the frame time is bounded.
#[allow(clippy::too_many_arguments)]
fn verify(
    mirror: Single<&CpuMirror<u32>>,
    graph: Res<PrismGraph>,
    report: Res<MaterialGraphReport>,
    consumers: Query<&MaterialConsumer>,
    colony: Res<Colony>,
    real: Res<Time<Real>>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Stats>,
) {
    s.frames += 1;
    if s.frames > 60 {
        let ms = real.delta_secs_f64() * 1000.0;
        s.ms_sum += ms;
        s.ms_max = s.ms_max.max(ms);
    }
    let Some(&[covered, total]) = mirror.latest().filter(|v| v[0] > 0) else {
        return;
    };
    let frac = covered as f32 / (GRID * GRID) as f32 * 100.0;
    window.title = format!(
        "Prism physarum: {} agents, {frac:.1}% of the plate covered, trail {:.0}",
        colony.agents,
        total as f32 / 256.0
    );
    let frames = s.frames;
    let early = *s.early.get_or_insert((frames, covered));
    let mean_ms = s.ms_sum / s.frames.saturating_sub(60).max(1) as f64;

    // The graph: the material consumer depends on the last diffuse, so it reads this frame's trail.
    let fresh = consumers
        .iter()
        .next()
        .and_then(|c| graph.find(&c.label))
        .zip(graph.find("diffuse_ba"))
        .is_some_and(|(material, diffuse)| graph.depends_on(material, diffuse));
    let ordered = graph
        .find("agents_a")
        .zip(graph.find("diffuse_ba"))
        .is_some_and(|(a, d)| graph.depends_on(d, a));
    let grew = covered as f32 >= 1.3 * early.1 as f32 && s.frames >= early.0 + 100;
    // Wall-clock budget: the work is on the GPU (typically ≈ 10 ms a frame in release; this is a
    // loose bound for a debug build on a loaded machine, not a performance claim).
    let in_budget = s.frames <= 120 || mean_ms < 120.0;
    let ok =
        grew && fresh && ordered && report.lagging.is_empty() && in_budget && !graph.has_errors();
    check.set(
        ok,
        format!(
            "{} agents; coverage {:.2}% → {frac:.2}% ({}→{covered} texels, ×{:.1}); the material reads \
             the frame's own trail: {fresh}, kernels ordered: {ordered}, stale reads: {}; frame \
             {mean_ms:.1} ms mean, {:.1} ms worst",
            colony.agents,
            early.1 as f32 / (GRID * GRID) as f32 * 100.0,
            early.1,
            covered as f32 / early.1.max(1) as f32,
            report.lagging.len(),
            s.ms_max
        ),
    );
}
