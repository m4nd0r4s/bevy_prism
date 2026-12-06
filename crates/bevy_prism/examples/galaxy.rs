//! Galaxy: 32 768 self-gravitating stars (a bulge and a disc with two spiral arms) and 262 144
//! massless tracers of dust and gas, integrated every frame on the GPU with a tiled, softened
//! O(N²) force, drawn as additive sprites with black-body colors, bloom and a tonemapped look.
//! Original procedural art and my own N-body (it shares nothing with the `n_body*` benchmarks).
//!
//! - **Force** (`assets/shaders/galaxy/force.wesl`): every workgroup stages 256 sources at a time
//!   in shared memory; each thread sums them for its star (1.07 billion pair interactions a frame).
//!   The tracers feel a coarse copy of the stars (every 16th, 16× the mass), 2 048 sources.
//! - **Integrator** (`.../step.wesl`): leapfrog; the same kernel writes each body's draw instance
//!   (position, size, black-body color of the star's temperature) and, with a workgroup
//!   reduction, the energy, momentum and angular momentum partial sums that the CPU adds up.
//! - **Draw**: two `GpuInstances` (stars, tracers) with `assets/shaders/galaxy_star.wgsl`, a
//!   camera-facing gaussian sprite drawn additively into an HDR target, then bloom.
//! - A slow orbiting camera (it moves by itself).
//!
//! Check (`PRISM_EXIT_AFTER=300`, fixed 1/60 s step): the total energy is negative (the galaxy is
//! bound) and drifts less than 1.5%, the linear momentum moves less than 0.3% of the galaxy's
//! m·v, the angular momentum less than 1% (all measured from the first frame), the galaxy keeps
//! rotating (the angular momentum stays), and the frame time (wall clock, a loose budget: the
//! work is on the GPU) stays bounded.
//!
//!   cargo run --release -p bevy_prism --example galaxy
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example galaxy   # exits and prints PASS
//!   PRISM_GALAXY_BODIES=65536 ...                                    # more stars (a multiple of 256)
//!
//! Record the loop for the website: `scripts/record.sh galaxy`.
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, RecordPreset, fixed_step_under_check,
};
use bevy_prism::prelude::*;

/// Tracers (massless dust and gas).
const TRACERS: u32 = 262_144;
/// Every `STRIDE`-th star is a source of the tracers' field.
const STRIDE: u32 = 16;
/// Plummer softening (length² = ε²), in units of the disc's scale length.
const EPS2: f32 = 0.006;
/// Time step per frame (units where G = 1, the disc's scale length = 1, total mass = 1: the disc
/// at r = 2 turns once in about 21 time units).
const DT: f32 = 0.02;
/// Seconds of the website loop; the camera swings once per loop.
const LOOP_SECS: f32 = 8.0;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/galaxy/seed.wesl")]
struct Seed {
    #[storage(write)]
    pos: GpuBuffer<Vec4>,
    #[storage(write)]
    vel: GpuBuffer<Vec4>,
    #[param]
    seed: u32,
    #[variant]
    tracer: bool,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/galaxy/coarse.wesl")]
struct Coarse {
    #[storage(read)]
    stars: GpuBuffer<Vec4>,
    #[storage(write)]
    coarse: GpuBuffer<Vec4>,
    #[param]
    stride: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/galaxy/force.wesl")]
struct Force {
    #[storage(read)]
    targets: GpuBuffer<Vec4>,
    #[storage(read)]
    sources: GpuBuffer<Vec4>,
    #[storage(write)]
    acc: GpuBuffer<Vec4>,
    #[param]
    eps2: f32,
    #[param]
    n_src: u32,
    #[param]
    skip_self: u32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/galaxy/step.wesl")]
struct Step {
    #[storage(read_write)]
    pos: GpuBuffer<Vec4>,
    #[storage(read_write)]
    vel: GpuBuffer<Vec4>,
    #[storage(read)]
    acc: GpuBuffer<Vec4>,
    #[storage(write)]
    inst: GpuBuffer<InstanceTransform>,
    #[storage(write)]
    partials: GpuBuffer<Vec4>,
    #[param]
    dt: f32,
    #[param]
    bright: f32,
    #[variant]
    tracer: bool,
}

#[derive(Resource)]
struct Galaxy {
    n: u32,
}

fn bodies() -> u32 {
    let n = std::env::var("PRISM_GALAXY_BODIES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(32_768);
    (n.max(4096) / 256) * 256
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism: galaxy".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(RecordPreset::new(LOOP_SECS).warmup(8.0).xfade(1.5).camera(
        |t, period, tf, _| {
            let phase = std::f32::consts::TAU * t / period;
            *tf = camera_pose(0.25 + 0.55 * phase.sin(), 0.80 + 0.07 * (phase * 2.0).cos());
        },
    ))
    .insert_resource(ClearColor(Color::srgb(0.003, 0.004, 0.011)))
    .add_kernel::<Seed>()
    .add_kernel::<Coarse>()
    .add_kernel::<Force>()
    .add_kernel::<Step>()
    .add_systems(Startup, setup)
    .add_systems(Update, (orbit, verify))
    .run()
}

/// The camera at azimuth `az` (rad) and elevation `el` (rad) around the galaxy.
fn camera_pose(az: f32, el: f32) -> Transform {
    let r = 12.3;
    let eye = Vec3::new(az.sin() * el.cos(), el.sin(), az.cos() * el.cos()) * r;
    Transform::from_translation(eye).looking_at(Vec3::new(0.0, -0.3, 0.0), Vec3::Y)
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    assets: Res<AssetServer>,
) {
    let n = bodies();
    let sources = n / STRIDE;
    let new_state = |gpu: &mut GpuAssets, count: u32| {
        (
            gpu.buffer_uninit::<Vec4>(u64::from(count)),
            gpu.buffer_uninit::<Vec4>(u64::from(count)),
            gpu.buffer_uninit::<Vec4>(u64::from(count)),
            gpu.buffer_uninit::<InstanceTransform>(u64::from(count)),
        )
    };
    let (pos_s, vel_s, acc_s, inst_s) = new_state(&mut gpu, n);
    let (pos_t, vel_t, acc_t, inst_t) = new_state(&mut gpu, TRACERS);
    let coarse = gpu.buffer_uninit::<Vec4>(u64::from(sources));
    let partials = gpu.buffer_uninit::<Vec4>(u64::from(n / 256 * 2));
    let scratch = gpu.buffer_uninit::<Vec4>(2);

    // Seeds, once.
    commands.spawn((
        Seed { pos: pos_s.clone(), vel: vel_s.clone(), seed: 7, tracer: false },
        Dispatch::per_element(&pos_s),
        RunOnce,
    ));
    commands.spawn((
        Seed { pos: pos_t.clone(), vel: vel_t.clone(), seed: 11, tracer: true },
        Dispatch::per_element(&pos_t),
        RunOnce,
    ));
    // Each frame: the coarse sources, the two forces, the two integrators, in this order. The graph
    // derives the same order from the buffers they use; spawn order only settles ties.
    commands.spawn((
        Coarse { stars: pos_s.clone(), coarse: coarse.clone(), stride: STRIDE },
        Dispatch::per_element(&coarse),
        GpuLabel::new("coarse"),
    ));
    commands.spawn((
        Force {
            targets: pos_s.clone(),
            sources: pos_s.clone(),
            acc: acc_s.clone(),
            eps2: EPS2,
            n_src: n,
            skip_self: 1,
        },
        Dispatch::per_element(&pos_s),
        GpuLabel::new("force_stars"),
    ));
    commands.spawn((
        Force {
            targets: pos_t.clone(),
            sources: coarse.clone(),
            acc: acc_t.clone(),
            eps2: EPS2,
            n_src: sources,
            skip_self: 0,
        },
        Dispatch::per_element(&pos_t),
        GpuLabel::new("force_tracers"),
    ));
    commands.spawn((
        Step {
            pos: pos_s.clone(),
            vel: vel_s,
            acc: acc_s,
            inst: inst_s.clone(),
            partials: partials.clone(),
            dt: DT,
            bright: 1.0,
            tracer: false,
        },
        Dispatch::per_element(&pos_s),
        GpuLabel::new("step_stars"),
    ));
    commands.spawn((
        Step {
            pos: pos_t.clone(),
            vel: vel_t,
            acc: acc_t,
            inst: inst_t.clone(),
            partials: scratch,
            dt: DT,
            bright: 0.032,
            tracer: true,
        },
        Dispatch::per_element(&pos_t),
        GpuLabel::new("step_tracers"),
    ));
    commands.spawn(CpuMirror::new(&partials));
    commands.insert_resource(Galaxy { n });

    // The two draws share one quad and one shader.
    let quad = meshes.add(Rectangle::new(2.0, 2.0));
    let shader = assets.load("shaders/galaxy_star.wgsl");
    for (inst, count) in [(&inst_t, TRACERS), (&inst_s, n)] {
        commands.spawn((
            Mesh3d(quad.clone()),
            GpuInstances::count(inst, count),
            GpuInstanceMaterial::with_shader(shader.clone()).with_blend(InstanceBlend::Additive),
        ));
    }
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Hdr,
        Bloom { intensity: 0.28, ..Bloom::NATURAL },
        Tonemapping::TonyMcMapface,
        Msaa::Off,
        camera_pose(0.25, 0.8),
    ));
}

/// Without a recording, the camera drifts around the galaxy on its own.
fn orbit(time: Res<Time>, mut cam: Single<&mut Transform, With<ExampleCaptureCamera>>) {
    let t = time.elapsed_secs();
    **cam = camera_pose(0.25 + t * 0.07, 0.8 + 0.07 * (t * 0.3).cos());
}

#[derive(Default)]
struct Drift {
    base: Option<(f32, Vec3, f32)>,
    worst: (f32, f32, f32),
    frames: u32,
    ms_sum: f64,
    ms_max: f64,
}

/// Check: bound, and the conserved quantities stay put.
fn verify(
    mirror: Single<&CpuMirror<Vec4>>,
    galaxy: Res<Galaxy>,
    real: Res<Time<Real>>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Drift>,
) {
    s.frames += 1;
    if s.frames > 60 {
        let ms = real.delta_secs_f64() * 1000.0;
        s.ms_sum += ms;
        s.ms_max = s.ms_max.max(ms);
    }
    let Some(parts) = mirror.latest() else { return };
    // Sum the workgroups' partials: (K, U, m) and (p, L_y).
    let (mut k, mut u, mut m, mut p, mut ly) = (0.0f64, 0.0f64, 0.0f64, Vec3::ZERO, 0.0f64);
    for pair in parts.as_chunks::<2>().0 {
        k += f64::from(pair[0].x);
        u += f64::from(pair[0].y);
        m += f64::from(pair[0].z);
        p += pair[1].truncate();
        ly += f64::from(pair[1].w);
    }
    if m < 0.99 {
        return; // not seeded yet
    }
    let (k, u, ly) = (k as f32, u as f32, ly as f32);
    let e = k + u;
    let (e0, p0, l0) = *s.base.get_or_insert((e, p, ly));
    let m = m as f32;
    let vrms = (2.0 * k / m).sqrt();
    let de = ((e - e0) / e0.abs()).abs();
    let dp = (p - p0).length() / (m * vrms);
    let dl = ((ly - l0) / l0.abs()).abs();
    s.worst = (s.worst.0.max(de), s.worst.1.max(dp), s.worst.2.max(dl));
    window.title = format!(
        "Prism galaxy: {} stars, {TRACERS} tracers, E {e:.4} (drift {:.3}%), |Δp| {:.4}%",
        galaxy.n,
        de * 100.0,
        dp * 100.0
    );
    let frames = s.frames;
    let mean_ms = s.ms_sum / f64::from(frames.saturating_sub(60).max(1));
    // Wall clock: the work is on the GPU (≈ 10 ms a frame in release); a loose bound for a debug
    // build on a loaded machine, not a performance claim.
    let in_budget = frames <= 120 || mean_ms < 250.0;
    let (we, wp, wl) = s.worst;
    let ok = e < 0.0
        && we < 0.015
        && wp < 0.003
        && wl < 0.01
        && l0.abs() > 0.05
        && ly.abs() > 0.5 * l0.abs()
        && in_budget
        && frames >= 40;
    let pairs = f64::from(galaxy.n) * f64::from(galaxy.n) / 1e9;
    check.set(
        ok,
        format!(
            "{} stars + {TRACERS} tracers: E = {e:.4} (K {k:.4}, U {u:.4}; bound: {}), worst drift: \
             energy {:.3}%, momentum {:.4}% of m·v, angular momentum {:.3}% (L_y {ly:.4}); \
             {pairs:.2} G pair interactions a frame; frame {mean_ms:.1} ms mean, {:.1} ms worst",
            galaxy.n,
            e < 0.0,
            we * 100.0,
            wp * 100.0,
            wl * 100.0,
            s.ms_max
        ),
    );
}
