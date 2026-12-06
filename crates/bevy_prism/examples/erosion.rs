//! Erosion: live hydraulic erosion of an island on a 1024² heightmap, all in compute on storage
//! textures, shaded by a terrain `SurfaceMaterial` that reads the very same textures. Rain falls,
//! flows downhill, carries sediment away and lays it down; rivers carve channels into the strata of
//! hard and soft rock. Original procedural art.
//!
//! - **The pipe model** (Mei et al. 2007), four kernels in one `ComputeSequence` that runs eight
//!   iterations a frame (`assets/shaders/erosion/`): `flux` (water pushed to the four neighbors by the
//!   difference of the water surfaces), `water` (new depth and velocity, rain), `erode` (the bed gives
//!   sediment up where the water could carry more and takes it back where it carries too much, by
//!   steepness, speed and depth; hard rock gives up less) and `transport` (the sediment moves with
//!   the water, which evaporates a little). The state lives in a `DoubleTexture`, the fluxes in
//!   another; the `.swap(..)` calls are the ping-pongs.
//! - **`publish` and `measure`** end the sequence: the state is copied to a plain texture for the
//!   material (and the moisture, which remembers where water has been, is updated), and a workgroup
//!   reduction writes the height, roughness and discharge statistics the check reads.
//! - **The material** (`assets/materials/erosion_terrain.wesl`): `#[storage_texture(read)]` on the
//!   published state and on the moisture. `vertex()` raises the plate, `surface()` blends rock (by
//!   its strata), soil, grass, beach, snow and wet sediment by slope, height and moisture, and
//!   shades the sea, lakes and rivers as glossy water.
//! - **Rain**: a storm drifts around the island; hold the left mouse button over the terrain to
//!   paint your own.
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step): the bed's height variance changes (by 0.1%, it
//! moves slowly: −0.3% at frame 200, −1.8% at 1100), channels
//! form (the mean |Laplacian| of the bed, the sharpness of what water has carved, grows, and so does
//! how concentrated the water's discharge is), the material is a consumer of the sequence in the
//! graph (it reads this frame's terrain), and the frame time (wall clock, a loose budget: the work
//! is on the GPU) stays bounded.
//!
//!   cargo run --release -p bevy_prism --example erosion
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example erosion   # exits and prints PASS
//!
//! Record the loop for the website: `scripts/record.sh erosion`.
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    fixed_step_under_check,
};
use bevy_prism::material::consumer::{MaterialConsumer, MaterialGraphReport};
use bevy_prism::prelude::*;

/// Side of the textures (texels); the horizontal unit of the simulation.
const GRID: u32 = 1024;
/// World size of the plate (m); the terrain's vertical exaggeration is 1.5.
const PLANE: f32 = 40.0;
const HSCALE: f32 = PLANE / GRID as f32 * 1.5;
/// Sea level and the height of the highest peaks, in grid units.
const SEA: f32 = 5.0;
const TOP: f32 = 110.0;
/// Workgroups per side of the measurement (16×16 texels each).
const GROUPS: u32 = GRID / 16;
/// The website loop and the storm's period.
const LOOP_SECS: f32 = 8.0;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/seed.wesl")]
struct Seed {
    #[storage_texture(ping_pong, format = "rgba32float")]
    terrain: DoubleTexture,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/flux.wesl")]
struct Flux {
    #[storage_texture(ping_pong, format = "rgba32float")]
    terrain: DoubleTexture,
    #[storage_texture(ping_pong, format = "rgba32float")]
    flux: DoubleTexture,
    #[storage(read)]
    params: GpuBuffer<Vec4>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/water.wesl")]
struct Water {
    #[storage_texture(ping_pong, format = "rgba32float")]
    terrain: DoubleTexture,
    #[storage_texture(ping_pong, format = "rgba32float")]
    flux: DoubleTexture,
    #[storage_texture(write, format = "rgba32float")]
    vel: GpuTexture,
    #[storage(read)]
    params: GpuBuffer<Vec4>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/erode.wesl")]
struct Erode {
    #[storage_texture(ping_pong, format = "rgba32float")]
    terrain: DoubleTexture,
    #[storage_texture(read, format = "rgba32float")]
    vel: GpuTexture,
    #[storage(read)]
    params: GpuBuffer<Vec4>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/transport.wesl")]
struct Transport {
    #[storage_texture(ping_pong, format = "rgba32float")]
    terrain: DoubleTexture,
    #[storage_texture(read, format = "rgba32float")]
    vel: GpuTexture,
    #[storage(read)]
    params: GpuBuffer<Vec4>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/publish.wesl")]
struct Publish {
    #[storage_texture(ping_pong, format = "rgba32float")]
    terrain: DoubleTexture,
    #[storage_texture(write, format = "rgba32float")]
    display: GpuTexture,
    #[storage_texture(read_write, format = "r32float")]
    moisture: GpuTexture,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/erosion/measure.wesl")]
struct Measure {
    #[storage_texture(read, format = "rgba32float")]
    display: GpuTexture,
    #[storage_texture(read, format = "rgba32float")]
    vel: GpuTexture,
    #[storage(write)]
    partials: GpuBuffer<Vec4>,
    /// Discharge (depth × speed) above which a texel counts as carrying a channel.
    #[param]
    q_level: f32,
}

/// The terrain: reads the published state and the moisture.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/erosion_terrain.wesl")]
struct Terrain {
    #[storage_texture(read, format = "rgba32float")]
    state: GpuTexture,
    #[storage_texture(read, format = "r32float")]
    moist: GpuTexture,
    #[param]
    size: f32,
    #[param]
    plane: f32,
    /// World height per grid unit of height.
    #[param]
    hscale: f32,
    #[param]
    sea: f32,
    #[param]
    top: f32,
}

/// The erosion's knobs. `PRISM_EROSION_PARAMS` overrides them, comma separated: iterations per
/// frame, dt, base rain, capacity, dissolving, depositing, evaporation, max depth.
#[derive(Resource, Clone, Copy)]
struct Knobs {
    iters: u32,
    dt: f32,
    rain: f32,
    capacity: f32,
    dissolve: f32,
    deposit: f32,
    evaporation: f32,
    max_depth: f32,
}

impl Knobs {
    fn from_env() -> Self {
        let mut v = [8.0, 0.05, 0.0008, 0.5, 0.02, 0.5, 0.05, 0.5];
        if let Ok(text) = std::env::var("PRISM_EROSION_PARAMS") {
            for (slot, x) in v.iter_mut().zip(text.split(',')) {
                if let Ok(x) = x.trim().parse() {
                    *slot = x;
                }
            }
        }
        Self {
            iters: v[0] as u32,
            dt: v[1],
            rain: v[2],
            capacity: v[3],
            dissolve: v[4],
            deposit: v[5],
            evaporation: v[6],
            max_depth: v[7],
        }
    }
}

#[derive(Resource)]
struct Sim {
    params: GpuBuffer<Vec4>,
    knobs: Knobs,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism: erosion".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(RecordPreset::new(LOOP_SECS).warmup(14.0).xfade(1.5).orbit(
        Vec3::new(0.0, 2.2, 0.0),
        29.0,
        14.5,
        18.0,
        24.0,
    ))
    .insert_resource(ClearColor(Color::srgb(0.46, 0.57, 0.74)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.62, 0.70, 0.95),
        brightness: 900.0,
        ..default()
    })
    .insert_resource(DirectionalLightShadowMap { size: 4096 })
    .insert_resource(Knobs::from_env())
    .add_kernel::<Seed>()
    .add_kernel::<Flux>()
    .add_kernel::<Water>()
    .add_kernel::<Erode>()
    .add_kernel::<Transport>()
    .add_kernel::<Publish>()
    .add_kernel::<Measure>()
    .add_surface_material::<Terrain>()
    .add_systems(Startup, setup)
    .add_systems(Update, (drive, orbit, verify))
    .run()
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut terrains: ResMut<Assets<Terrain>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    knobs: Res<Knobs>,
) {
    let n = GRID;
    let terrain = gpu.double_texture_2d((n, n), TextureFormat::Rgba32Float);
    let flux = gpu.double_texture_2d((n, n), TextureFormat::Rgba32Float);
    let vel = gpu.storage_texture_2d((n, n), TextureFormat::Rgba32Float);
    let display = gpu.storage_texture_2d((n, n), TextureFormat::Rgba32Float);
    let moisture = gpu.storage_texture_2d((n, n), TextureFormat::R32Float);
    let params = gpu.buffer(vec![Vec4::ZERO; 4]);
    let partials = gpu.buffer_uninit::<Vec4>(u64::from(GROUPS * GROUPS * 2));
    let grid = Dispatch::threads_3d(UVec3::new(n, n, 1));

    commands.spawn((Seed { terrain: terrain.clone() }, grid.clone(), RunOnce));
    // One iteration = flux → water → erode → transport; the swaps are the ping-pongs. A terrain
    // swap per kernel that writes it, a flux swap for the flux.
    let sim = ComputeSequence::new("erosion")
        .repeat(knobs.iters, |s, _| {
            s.step(
                Flux { terrain: terrain.clone(), flux: flux.clone(), params: params.clone() },
                grid.clone(),
            )
            .swap(&flux)
            .step(
                Water {
                    terrain: terrain.clone(),
                    flux: flux.clone(),
                    vel: vel.clone(),
                    params: params.clone(),
                },
                grid.clone(),
            )
            .swap(&terrain)
            .step(
                Erode { terrain: terrain.clone(), vel: vel.clone(), params: params.clone() },
                grid.clone(),
            )
            .swap(&terrain)
            .step(
                Transport { terrain: terrain.clone(), vel: vel.clone(), params: params.clone() },
                grid.clone(),
            )
            .swap(&terrain)
        })
        .step(
            Publish {
                terrain: terrain.clone(),
                display: display.clone(),
                moisture: moisture.clone(),
            },
            grid.clone(),
        )
        .step(
            Measure {
                display: display.clone(),
                vel: vel.clone(),
                partials: partials.clone(),
                q_level: 0.02,
            },
            grid,
        );
    commands.spawn((sim, RunEvery::Frame));
    commands.spawn(CpuMirror::new(&partials));
    commands.insert_resource(Sim { params, knobs: *knobs });

    // The terrain: a finely subdivided plate that the material raises.
    let plate = Plane3d::default().mesh().size(PLANE, PLANE).subdivisions(511).build();
    let material = terrains.add(Terrain {
        state: display,
        moist: moisture,
        size: n as f32,
        plane: PLANE,
        hscale: HSCALE,
        sea: SEA,
        top: TOP,
    });
    commands.spawn((Mesh3d(meshes.add(plate)), MeshMaterial3d(material)));
    // The sea beyond the plate: one flat plane a hair below the plate's own sea level, in the
    // water's deep color, that the fog melts into the sky.
    let sea = standard.add(StandardMaterial {
        base_color: Color::linear_rgb(0.015, 0.09, 0.22),
        perceptual_roughness: 0.05,
        reflectance: 0.55,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(1200.0, 1200.0))),
        MeshMaterial3d(sea),
        Transform::from_xyz(0.0, SEA * HSCALE - 0.01, 0.0),
    ));

    commands.spawn((
        DirectionalLight {
            color: Color::srgb(1.0, 0.86, 0.68),
            illuminance: 15_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-24.0, 14.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            minimum_distance: 1.0,
            maximum_distance: 90.0,
            first_cascade_far_bound: 20.0,
            overlap_proportion: 0.2,
        }
        .build(),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Hdr,
        Bloom { intensity: 0.12, ..Bloom::NATURAL },
        Tonemapping::TonyMcMapface,
        DistanceFog {
            color: Color::srgb(0.42, 0.50, 0.66),
            falloff: FogFalloff::Linear { start: 38.0, end: 120.0 },
            ..default()
        },
        Msaa::Off,
        bevy_prism::example::orbit_pose(Vec3::new(0.0, 3.0, 1.0), 37.0, 21.0, 0.3),
    ));
}

/// Without a recording the camera drifts around the island.
fn orbit(time: Res<Time>, mut cam: Single<&mut Transform, With<ExampleCaptureCamera>>) {
    let a = 0.3 + 0.35 * (time.elapsed_secs() * 0.12).sin();
    **cam = bevy_prism::example::orbit_pose(Vec3::new(0.0, 3.0, 1.0), 37.0, 21.0, a);
}

/// Per frame: the erosion's constants, the storm that drifts over the island once per loop, and the
/// brush (hold the left mouse button over the terrain).
#[allow(clippy::too_many_arguments)]
fn drive(
    mut gpu: GpuAssets,
    sim: Res<Sim>,
    time: Res<Time>,
    buttons: Res<ButtonInput<MouseButton>>,
    caps: Res<ExampleCaptures>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
) {
    let k = sim.knobs;
    let size = GRID as f32;
    let phase = time.elapsed_secs() / LOOP_SECS * std::f32::consts::TAU;
    let storm = Vec2::splat(size * 0.5) + Vec2::new(phase.cos(), phase.sin()) * size * 0.2;
    let mut brush = Vec4::ZERO;
    if !caps.is_offscreen()
        && buttons.pressed(MouseButton::Left)
        && let Some(cursor) = window.cursor_position()
        && let Ok(ray) = camera.0.viewport_to_world(camera.1, cursor)
        && let Some(d) =
            ray.intersect_plane(Vec3::new(0.0, 3.0, 0.0), InfinitePlane3d::new(Vec3::Y))
    {
        let hit = ray.get_point(d);
        let t = Vec2::new(hit.x / PLANE + 0.5, hit.z / PLANE + 0.5) * size;
        brush = Vec4::new(t.x, t.y, 45.0, 0.35);
    }
    gpu.write_range(
        &sim.params,
        0,
        &[
            Vec4::new(k.dt, k.rain, k.capacity, k.dissolve),
            Vec4::new(k.deposit, k.evaporation, k.max_depth, 0.0),
            brush,
            Vec4::new(storm.x, storm.y, size * 0.16, 0.06),
        ],
    );
}

#[derive(Default)]
struct Stats {
    base: Option<Row>,
    frames: u32,
    ms_sum: f64,
    ms_max: f64,
}

/// One reading of the terrain's statistics.
#[derive(Clone, Copy)]
struct Row {
    variance: f32,
    sharpness: f32,
    /// N Σq² / (Σq)²: higher when the discharge is carried by fewer texels (channels).
    concentration: f32,
    wet: f32,
}

/// Check: the heights change and channels form.
#[allow(clippy::too_many_arguments)]
fn verify(
    mirror: Single<&CpuMirror<Vec4>>,
    graph: Res<PrismGraph>,
    report: Res<MaterialGraphReport>,
    consumers: Query<&MaterialConsumer>,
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
    let Some(parts) = mirror.latest() else { return };
    let (mut a, mut b) = ([0.0f64; 4], [0.0f64; 4]);
    for pair in parts.as_chunks::<2>().0 {
        for i in 0..4 {
            a[i] += f64::from(pair[0][i]);
            b[i] += f64::from(pair[1][i]);
        }
    }
    let n = a[3];
    if n < f64::from(GRID * GRID) * 0.99 {
        return; // not published yet
    }
    let mean = a[0] / n;
    let row = Row {
        variance: (a[1] / n - mean * mean) as f32,
        sharpness: (a[2] / n) as f32,
        concentration: if b[0] > 1e-9 { (n * b[1] / (b[0] * b[0])) as f32 } else { 0.0 },
        wet: (b[2] / n) as f32,
    };
    let base = *s.base.get_or_insert(row);
    window.title = format!(
        "Prism erosion: height variance {:.1}, sharpness {:.4}, {:.2}% of the island carries a channel",
        row.variance,
        row.sharpness,
        row.wet * 100.0
    );
    let frames = s.frames;
    let mean_ms = s.ms_sum / f64::from(frames.saturating_sub(60).max(1));
    let dvar = (row.variance - base.variance).abs() / base.variance.max(1e-6);
    let channels =
        row.sharpness > 1.12 * base.sharpness && row.concentration > 1.2 * base.concentration;
    let fresh = consumers
        .iter()
        .next()
        .and_then(|c| graph.find(&c.label))
        .zip(graph.find("erosion"))
        .is_some_and(|(material, seq)| graph.depends_on(material, seq));
    // Wall clock: the work is on the GPU (a few ms in release); a loose bound for a debug build on a
    // loaded machine, not a performance claim.
    let in_budget = frames <= 120 || mean_ms < 250.0;
    let ok = dvar > 0.001
        && channels
        && fresh
        && report.lagging.is_empty()
        && in_budget
        && !graph.has_errors()
        && frames >= 60;
    check.set(
        ok,
        format!(
            "height variance {:.1} → {:.1} ({:+.1}%); channels: sharpness {:.4} → {:.4} (×{:.2}), \
             concentration {:.1} → {:.1} (×{:.2}), {:.2}% of the island carries a channel; \
             the material reads this frame's terrain: {fresh}, stale reads: {}; frame {mean_ms:.1} ms \
             mean, {:.1} ms worst",
            base.variance,
            row.variance,
            dvar * 100.0 * (row.variance - base.variance).signum(),
            base.sharpness,
            row.sharpness,
            row.sharpness / base.sharpness.max(1e-9),
            base.concentration,
            row.concentration,
            row.concentration / base.concentration.max(1e-9),
            row.wet * 100.0,
            report.lagging.len(),
            s.ms_max
        ),
    );
}
