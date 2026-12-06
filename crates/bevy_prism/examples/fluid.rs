//! 512² 2D fluid ("stable fluids") entirely on the GPU, as **one** `ComputeSequence`: splat →
//! advection → divergence → pressure (40 Jacobi iterations) → projection → dye advection →
//! measurement, ≈ 50 dispatches per frame in a single graph node. Velocity and pressure are
//! `DoubleBuffer`s and the dye is a `DoubleTexture`; the ping-pong swaps are the sequence's
//! `.swap(..)` calls. The dye is shown in a `Sprite`.
//!
//! The pressure uses the 40 Jacobi iterations as the smoother of a multigrid V-cycle (512² → 16²,
//! the same `Jacobi` kernel on every level, assembled in Rust with `ComputeSequence`). With
//! `PRISM_FLUID_SOLVER=jacobi`, the 40 iterations run only at 512², as in proposal §7.5: Jacobi
//! alone only "diffuses" the divergence (≈ 97% of it remains every frame, and the check fails on
//! purpose).
//!
//! Drag the mouse with the left button to push the fluid and drop dye. During the first
//! 150 frames, with no mouse, a script of jets runs on its own.
//!
//! Check (with `PRISM_EXIT_AFTER`): four `prism_std` `Sum<f32>` reductions per frame
//! (|div| before and after the projection, |∂u/∂x| + |∂v/∂y| and the dye mass), read with
//! `CpuMirror`.
//!
//!   cargo run -p bevy_prism --example fluid
//!   PRISM_EXIT_AFTER=400 cargo run -p bevy_prism --example fluid   # exits and prints PASS
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin, RecordPreset};
use bevy_prism::prelude::*;
use bevy_prism::std_algos::prelude::Sum;

const N: u32 = 512;
const JACOBI: u32 = 40;
const VIEW: f32 = 720.0;
/// The script's jets stop on this frame; the dye mass is measured from then on.
const SCRIPT_END: u32 = 150;

#[gpu_type(module = "fluid::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct FluidParams {
    pos: Vec2,
    force: Vec2,
    color: Vec4,
    radius: f32,
    dt: f32,
    vel_decay: f32,
    dye_decay: f32,
    strength: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/splat.wesl")]
struct Splat {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage_texture(ping_pong, format = "rgba16float")]
    dye: DoubleTexture,
    #[storage(read)]
    params: GpuBuffer<FluidParams>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/advect.wesl")]
struct Advect {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage(read)]
    params: GpuBuffer<FluidParams>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/divergence.wesl")]
struct Divergence {
    #[storage(ping_pong)] // only reads `vel_in` (the front)
    vel: DoubleBuffer<Vec2>,
    #[storage(write)]
    div: GpuBuffer<f32>,
    #[storage(ping_pong)] // only writes `p_out` (zeroes the initial guess)
    p: DoubleBuffer<f32>,
}

/// One damped Jacobi iteration of `L p = rhs` on an `n×n` grid (all levels).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/jacobi.wesl")]
struct Jacobi {
    #[storage(ping_pong)]
    p: DoubleBuffer<f32>,
    #[storage(read)]
    rhs: GpuBuffer<f32>,
    #[param]
    n: u32,
}

/// V-cycle, downward: fine level (`2n`) residual → coarse level (`n`) right-hand side.
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/mg_restrict.wesl")]
struct MgRestrict {
    #[storage(ping_pong)] // reads `fp_in`
    fp: DoubleBuffer<f32>,
    #[storage(read)]
    frhs: GpuBuffer<f32>,
    #[storage(write)]
    crhs: GpuBuffer<f32>,
    #[storage(ping_pong)] // zeroes `cp_out`
    cp: DoubleBuffer<f32>,
    #[param]
    n: u32,
}

/// V-cycle, upward: fine level (`n`) += interpolated correction from the coarse level (`n/2`).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/mg_prolong.wesl")]
struct MgProlong {
    #[storage(ping_pong)]
    fp: DoubleBuffer<f32>,
    #[storage(ping_pong)] // reads `cp_in`
    cp: DoubleBuffer<f32>,
    #[param]
    n: u32,
}

/// One pressure level: `p` (ping-pong), right-hand side and grid side.
#[derive(Clone)]
struct Level {
    p: DoubleBuffer<f32>,
    rhs: GpuBuffer<f32>,
    n: u32,
}

/// Jacobi iterations of level `l` (each one swaps the level's pressure).
fn smooth(seq: ComputeSequence, lv: &Level, iters: u32) -> ComputeSequence {
    let d = Dispatch::threads_3d(UVec3::new(lv.n, lv.n, 1));
    seq.repeat(iters, |s, _| {
        s.step(Jacobi { p: lv.p.clone(), rhs: lv.rhs.clone(), n: lv.n }, d.clone()).swap(&lv.p)
    })
}

/// Recursive V-cycle from level `l`: 3 Jacobi, down, up, 3 Jacobi; 10 on the coarsest.
/// With 6 levels (512² .. 16²) that is 5 × 6 + 10 = 40 Jacobi iterations.
fn v_cycle(seq: ComputeSequence, levels: &[Level]) -> ComputeSequence {
    let [fine, rest @ ..] = levels else { return seq };
    let Some(coarse) = rest.first() else { return smooth(seq, fine, 10) };
    let seq = smooth(seq, fine, 3)
        .step(
            MgRestrict {
                fp: fine.p.clone(),
                frhs: fine.rhs.clone(),
                crhs: coarse.rhs.clone(),
                cp: coarse.p.clone(),
                n: coarse.n,
            },
            Dispatch::threads_3d(UVec3::new(coarse.n, coarse.n, 1)),
        )
        .swap(&coarse.p);
    let seq = v_cycle(seq, rest)
        .step(
            MgProlong { fp: fine.p.clone(), cp: coarse.p.clone(), n: fine.n },
            Dispatch::threads_3d(UVec3::new(fine.n, fine.n, 1)),
        )
        .swap(&fine.p);
    smooth(seq, fine, 3)
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/project.wesl")]
struct Project {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage(ping_pong)] // only reads `p_in`
    p: DoubleBuffer<f32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/advect_dye.wesl")]
struct AdvectDye {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage_texture(ping_pong, format = "rgba16float")]
    dye: DoubleTexture,
    #[storage(read)]
    params: GpuBuffer<FluidParams>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/measure.wesl")]
struct Measure {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage_texture(ping_pong, format = "rgba16float")]
    dye: DoubleTexture,
    #[storage(read)]
    div: GpuBuffer<f32>,
    #[storage(write)]
    div_before: GpuBuffer<f32>,
    #[storage(write)]
    div_after: GpuBuffer<f32>,
    #[storage(write)]
    scale: GpuBuffer<f32>,
    #[storage(write)]
    mass: GpuBuffer<f32>,
    #[storage_texture(write, format = "rgba8unorm")]
    display: GpuTexture,
}

/// Per-cell measurement buffers and the totals (1 element each) summed by `prism_std`.
#[derive(Resource)]
struct Fluid {
    params: GpuBuffer<FluidParams>,
    terms: [GpuBuffer<f32>; 4],
    totals: [GpuBuffer<f32>; 4],
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Splat>()
        .add_kernel::<Advect>()
        .add_kernel::<Divergence>()
        .add_kernel::<Jacobi>()
        .add_kernel::<MgRestrict>()
        .add_kernel::<MgProlong>()
        .add_kernel::<Project>()
        .add_kernel::<AdvectDye>()
        .add_kernel::<Measure>()
        .add_systems(Startup, setup)
        .add_systems(Update, (input, reduce, verify))
        .insert_resource(record_preset())
        .insert_resource(ClearColor(Color::srgb(0.01, 0.012, 0.03)))
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let cells = (N * N) as usize;
    let vel = gpu.double_buffer(vec![Vec2::ZERO; cells]);
    let p = gpu.double_buffer(vec![0.0f32; cells]);
    let dye = gpu.double_texture_2d((N, N), TextureFormat::Rgba16Float);
    let display = gpu.storage_texture_2d((N, N), TextureFormat::Rgba8Unorm);
    let div = gpu.buffer_uninit::<f32>(cells as u64);
    let terms = [0; 4].map(|_| gpu.buffer_uninit::<f32>(cells as u64));
    let totals = [0; 4].map(|_| gpu.buffer(vec![0.0f32]));
    let params = gpu.buffer(vec![FluidParams::default()]);

    let grid = Dispatch::threads_3d(UVec3::new(N, N, 1));
    let (v, pr) = (vel.clone(), p.clone());
    let fluid = ComputeSequence::new("fluid")
        .step(Splat { vel: v.clone(), dye: dye.clone(), params: params.clone() }, grid.clone())
        .swap(&vel)
        .swap(&dye)
        .step(Advect { vel: v.clone(), params: params.clone() }, grid.clone())
        .swap(&vel)
        .step(Divergence { vel: v.clone(), div: div.clone(), p: pr.clone() }, grid.clone())
        .swap(&p);
    // Pressure: 40 Jacobi iterations, by default spread over a multigrid V-cycle (with
    // `PRISM_FLUID_SOLVER=jacobi`, all 40 at the 512² level, as in proposal §7.5).
    let level0 = Level { p: pr.clone(), rhs: div.clone(), n: N };
    let fluid = if std::env::var("PRISM_FLUID_SOLVER").is_ok_and(|v| v == "jacobi") {
        smooth(fluid, &level0, JACOBI)
    } else {
        let mut levels = vec![level0];
        while levels.len() < 6 {
            let n = levels.last().map_or(N, |l| l.n / 2);
            let len = (n * n) as usize;
            levels.push(Level {
                p: gpu.double_buffer(vec![0.0f32; len]),
                rhs: gpu.buffer_uninit(len as u64),
                n,
            });
        }
        v_cycle(fluid, &levels)
    };
    let fluid = fluid
        .step(Project { vel: v.clone(), p: pr.clone() }, grid.clone())
        .swap(&vel)
        .step(AdvectDye { vel: v.clone(), dye: dye.clone(), params: params.clone() }, grid.clone())
        .swap(&dye)
        .step(
            Measure {
                vel: v,
                dye,
                div,
                div_before: terms[0].clone(),
                div_after: terms[1].clone(),
                scale: terms[2].clone(),
                mass: terms[3].clone(),
                display: display.clone(),
            },
            grid,
        );
    commands.spawn((fluid, RunEvery::Frame));
    for t in &totals {
        commands.spawn(CpuMirror::new(t));
    }
    commands.insert_resource(Fluid { params, terms, totals });
    commands.spawn(Camera2d);
    commands
        .spawn(Sprite { custom_size: Some(Vec2::splat(VIEW)), ..Sprite::from_image(display.0) });
}

/// The frame's parameters: the mouse splat (drag with the left button) or the script's.
fn input(
    mut gpu: GpuAssets,
    fluid: Res<Fluid>,
    buttons: Res<ButtonInput<MouseButton>>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mut last: Local<Option<Vec2>>,
    mut frame: Local<u32>,
) {
    *frame += 1;
    let dt = 1.0 / 60.0;
    let to_grid = |w: Vec2| Vec2::new(w.x + VIEW / 2.0, VIEW / 2.0 - w.y) * (N as f32 / VIEW);
    let cursor = window
        .cursor_position()
        .and_then(|c| camera.0.viewport_to_world_2d(camera.1, c).ok())
        .map(to_grid);
    let hue = (*frame as f32 * 0.7) % 360.0;
    let color = Color::hsl(hue, 0.9, 0.5).to_linear().to_vec4() * 0.6;
    let mut p =
        FluidParams { dt, vel_decay: 0.999, dye_decay: 1.0, radius: 12.0, color, ..default() };
    if buttons.pressed(MouseButton::Left)
        && let Some(c) = cursor
    {
        let prev = last.unwrap_or(c);
        p.pos = c;
        p.force = ((c - prev) / (dt * dt) * 0.5).clamp_length_max(30_000.0);
        p.strength = 1.0;
        *last = Some(c);
    } else {
        *last = None;
        if *frame > 10 && *frame < SCRIPT_END {
            // Script: two slowly rotating jets, from opposite sides.
            let t = *frame as f32 * 0.02;
            let side = if (*frame / 2).is_multiple_of(2) { 1.0 } else { -1.0 };
            let dir = Vec2::new(t.cos(), t.sin()) * side;
            p.pos = Vec2::splat(N as f32 / 2.0) - dir * 140.0;
            p.force = dir * 1500.0;
            p.strength = 1.0;
        } else if *frame > 10 && std::env::var_os("PRISM_RECORD").is_some() {
            // Recording (`scripts/record.sh`): a brush that wanders on a Lissajous path forever, with
            // a slow dye decay so the picture does not saturate.
            let t = *frame as f32 * 0.012;
            let c = Vec2::splat(N as f32 / 2.0);
            p.pos = c + Vec2::new((t * 1.3).sin(), (t * 0.9 + 1.0).cos()) * N as f32 * 0.3;
            let dir = Vec2::new(1.3 * (t * 1.3).cos(), -0.9 * (t * 0.9 + 1.0).sin()).normalize();
            p.force = dir * 2200.0;
            p.strength = 1.0;
            p.dye_decay = 0.994;
        }
    }
    gpu.write_range(&fluid.params, 0, &[p]);
}

/// The frame's sums (prism_std's `Sum<f32>`, via `GpuCommands`). The graph places them after
/// the sequence, which writes the terms.
fn reduce(mut gpu: GpuCommands, fluid: Res<Fluid>) {
    for (terms, total) in fluid.terms.iter().zip(&fluid.totals) {
        gpu.run(Sum::new(terms, total));
    }
}

#[derive(Default)]
struct Stats {
    /// Σ|div| after / before the projection, summed over the frames with jets.
    ratio_sum: f32,
    forced: u32,
    /// Worst incompressibility index Σ|div| / Σ(|∂u/∂x| + |∂v/∂y|) without jets.
    worst_quiet: f32,
    quiet: u32,
    mass_ref: Option<f32>,
    mass_min: f32,
    mass_max: f32,
}

/// Check: (1) with jets, the projection removes most of each frame's divergence;
/// (2) without jets, the field is practically divergence-free (Σ|div| small compared to
/// Σ(|∂u/∂x| + |∂v/∂y|), the two terms that cancel out in an incompressible field); (3) the dye
/// mass is plausible after the jets stop: it grows no more than 10% and loses no more than 30%
/// (semi-Lagrangian advection with bilinear interpolation does not conserve mass; measured:
/// ≈ -17% over 450 frames).
fn verify(
    mirrors: Query<&CpuMirror<f32>>,
    fluid: Res<Fluid>,
    mut check: ResMut<ExampleCheck>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut s: Local<Stats>,
) {
    let read = |b: &GpuBuffer<f32>| {
        let m = mirrors.iter().find(|m| m.buffer() == b)?;
        Some((m.latest()?.first().copied()?, m.frame()))
    };
    let Some(sums) = fluid.totals.each_ref().map(read).into_iter().collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let frame = sums[0].1;
    if sums.iter().any(|(_, f)| *f != frame) {
        return; // reads from different frames
    }
    let [before, after, scale, mass] = [0, 1, 2, 3].map(|i| sums[i].0);
    if scale <= 0.0 || before.is_nan() || after.is_nan() {
        return;
    }
    let index = after / scale;
    if frame <= SCRIPT_END {
        s.ratio_sum += after / before.max(1e-6);
        s.forced += 1;
    } else if frame > SCRIPT_END + 20 {
        s.worst_quiet = s.worst_quiet.max(index);
        s.quiet += 1;
    }
    if frame > SCRIPT_END + 5 {
        if s.mass_ref.is_none() {
            (s.mass_ref, s.mass_min, s.mass_max) = (Some(mass), 1.0, 1.0);
        }
        let r = s.mass_ref.unwrap_or(mass);
        s.mass_min = s.mass_min.min(mass / r);
        s.mass_max = s.mass_max.max(mass / r);
    }
    window.title = format!(
        "Prism fluid 512²: Σ|div| {after:.1} ({:.2}% of Σ|∂u/∂x|+|∂v/∂y|), dye {mass:.0}",
        index * 100.0
    );
    let (Some(r), true) = (s.mass_ref, s.quiet >= 10 && s.forced >= 20) else { return };
    let forced = s.ratio_sum / s.forced as f32;
    let ok =
        forced < 0.4 && s.worst_quiet < 0.01 && r > 100.0 && s.mass_min > 0.7 && s.mass_max < 1.1;
    check.set(
        ok,
        format!(
            "projection: with jets Σ|div| after/before = {:.0}% (mean of {} frames); without jets \
             Σ|div| ≤ {:.2}% of Σ(|∂u/∂x|+|∂v/∂y|) ({} frames); dye mass {:.3}..{:.3} × {r:.0}",
            forced * 100.0,
            s.forced,
            s.worst_quiet * 100.0,
            s.quiet,
            s.mass_min,
            s.mass_max
        ),
    );
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(8.0).warmup(2.0).xfade(1.5).size(1080, 1080).pan_2d(
        Vec2::ZERO,
        0.6667,
        Vec2::new(10.0, 6.0),
    )
}
