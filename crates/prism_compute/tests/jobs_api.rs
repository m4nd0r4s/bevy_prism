//! GPU tests of the jobs API (Phase 2, wave 2): dynamic `ComputeJob`, `GpuCommands` +
//! `GpuAlgorithm`, `DoubleBuffer` (`#[storage(ping_pong)]`), `ComputeSequence` and the run modes
//! (`RunEvery::FixedHz`/`Fixed`, `RunOnChange`, `RunManual` + `trigger`).
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) each test prints `SKIP` and passes.
//!
//!   cargo test -p prism_compute --test jobs_api -- --nocapture

use std::sync::{Arc, Mutex};

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_compute::prelude::*;
use prism_compute::{GpuCommandQueue, JobValue, load_kernel_asset};
use prism_gpu::{GpuAssets, GpuBuffer};
use prism_shader::ShaderError;
use prism_test::{GpuTestContext, prism_test};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/append.wesl")]
struct Append {
    #[storage(read_write, atomic)]
    log: GpuBuffer<u32>,
    #[uniform]
    tag: UVec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/pp_inc.wesl")]
struct PpInc {
    #[storage(ping_pong)]
    c: DoubleBuffer<u32>,
    #[storage(read_write, atomic)]
    runs: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/jacobi.wesl")]
struct Jacobi {
    #[storage(ping_pong)]
    x: DoubleBuffer<f32>,
    #[storage(read)]
    b: GpuBuffer<f32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/tick.wesl")]
struct Tick {
    #[storage(read_write, atomic)]
    n: GpuBuffer<u32>,
    #[storage(read)]
    input: GpuBuffer<u32>,
    #[uniform]
    v: UVec4,
}

fn trigger(gpu: &mut GpuTestContext, e: Entity) {
    let w = gpu.world_mut();
    let mut st = SystemState::<GpuCommands>::new(w);
    st.get_mut(w).expect("GpuCommands").trigger(e);
    st.apply(w);
}

fn wait_ready(gpu: &mut GpuTestContext, e: Entity, what: &str) {
    gpu.update_until(what, 600, |w| {
        let s = w.entity(e).get::<JobStatus>().cloned().unwrap_or_default();
        assert!(!s.is_error(), "{what}: {s:?}");
        s.is_ready()
    });
}

fn tick(gpu: &mut GpuTestContext) -> (Tick, GpuBuffer<u32>) {
    gpu.add_kernel::<Tick>();
    let n = gpu.buffer(vec![0u32; 1]);
    let input = gpu.buffer(vec![0u32; 4]);
    (
        Tick {
            n: n.clone(),
            input,
            v: UVec4::ZERO,
        },
        n,
    )
}

/// E2_JOB: dynamic kernel by name (bind/set of a uniform, member and override) and wrong names →
/// `ShaderError` with "did you mean".
#[prism_test]
fn dynamic_job_by_name(gpu: &mut GpuTestContext) {
    let errors: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = errors.clone();
    gpu.app()
        .add_systems(Last, move |mut r: MessageReader<ShaderError>| {
            for e in r.read() {
                sink.lock()
                    .unwrap()
                    .push(format!("{} | {:?}", e.0.message, e.0.help));
            }
        });
    let scale = load_kernel_asset(gpu.world_mut(), "shaders/dyn_scale.wesl#scale");
    let input: Vec<f32> = (0..1000).map(|i| i as f32).collect();
    let a = gpu.buffer(input.clone());
    let out = gpu.buffer(vec![0.0f32; 1000]);
    let job = gpu.spawn((
        ComputeJob::new(scale.clone())
            .bind("input", &a)
            .bind("output", &out)
            .set("factor", 3.0f32)
            .set("params.offset", 1.0f32)
            .set("WG", 64u32),
        Dispatch::per_element(&a),
        RunOnce,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.update_until("the ComputeJob", 600, |w| {
        let e = w.entity(job);
        assert!(
            !e.get::<JobStatus>().unwrap().is_error(),
            "{:?}",
            e.get::<JobStatus>()
        );
        e.contains::<Paused>()
    });
    let got = gpu.read(&out);
    let want: Vec<f32> = input.iter().map(|x| x * 3.0 + 1.0).collect();
    assert_eq!(got, want);
    println!("PASS dynamic ComputeJob: bind/set by name (uniform, member, override)");

    // Wrong names: binding and value.
    let bad_bind = gpu.spawn((
        ComputeJob::new(scale.clone())
            .bind("input", &a)
            .bind("ouptut", &out)
            .set("factor", 1.0f32),
        Dispatch::per_element(&a),
    ));
    let bad_set = gpu.spawn((
        ComputeJob::new(scale)
            .bind("input", &a)
            .bind("output", &out)
            .set("factr", JobValue::from(1.0f32)),
        Dispatch::per_element(&a),
    ));
    gpu.update_until("the errors", 120, |w| {
        [bad_bind, bad_set]
            .iter()
            .all(|&e| w.entity(e).get::<JobStatus>().unwrap().is_error())
    });
    gpu.update_n(2);
    let errs = errors.lock().unwrap().clone();
    assert!(
        errs.iter()
            .any(|e| e.contains("ouptut") && e.contains("did you mean `output`?")),
        "{errs:#?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("factr") && e.contains("did you mean `factor`?")),
        "{errs:#?}"
    );
    println!("PASS ComputeJob: wrong name → ShaderError with \"did you mean\"");
}

#[derive(Resource)]
struct Log {
    buf: GpuBuffer<u32>,
    frames: u32,
}

/// Two dispatches recorded by a `GpuAlgorithm`.
struct TwoTags {
    log: GpuBuffer<u32>,
}

impl GpuAlgorithm for TwoTags {
    fn record(self, gpu: &mut GpuCommands) {
        for t in [1, 2] {
            gpu.dispatch(Append {
                log: self.log.clone(),
                tag: UVec4::splat(t),
            })
            .threads(1);
        }
    }

    fn register(app: &mut App) {
        app.add_kernel::<Append>();
    }
}

fn sys_a(mut gpu: GpuCommands, log: Option<Res<Log>>) {
    if let Some(log) = log.filter(|l| l.frames > 0) {
        gpu.run(TwoTags {
            log: log.buf.clone(),
        })
        .label("two_tags");
    }
}

fn sys_b(mut gpu: GpuCommands, log: Option<ResMut<Log>>) {
    if let Some(mut log) = log.filter(|l| l.frames > 0) {
        gpu.dispatch(Append {
            log: log.buf.clone(),
            tag: UVec4::splat(3),
        })
        .threads(1)
        .label("tag3");
        log.frames -= 1;
    }
}

/// E2_CMD: commands recorded by two systems (one via `GpuAlgorithm`) run in recording order, one
/// frame each.
#[prism_test]
fn gpu_commands_order_across_systems(gpu: &mut GpuTestContext) {
    gpu.app().add_gpu_algorithm::<TwoTags>();
    gpu.add_kernel::<Append>();
    // Warms up the kernel's pipeline (and validation).
    let warm = gpu.buffer(vec![0u32; 2]);
    gpu.run(
        Append {
            log: warm,
            tag: UVec4::ZERO,
        },
        Dispatch::threads(1),
    );
    gpu.app().add_systems(Update, (sys_a, sys_b.after(sys_a)));
    let buf = gpu.buffer(vec![0u32; 16]);
    gpu.world_mut().insert_resource(Log {
        buf: buf.clone(),
        frames: 3,
    });
    gpu.update_n(5);
    let log = gpu.read(&buf);
    assert_eq!(log[0], 9, "{log:?}");
    assert_eq!(&log[1..10], &[1, 2, 3, 1, 2, 3, 1, 2, 3], "{log:?}");
    println!(
        "PASS GpuCommands: recording order across two systems ({:?})",
        &log[1..10]
    );
}

/// E2_DBL: `#[storage(ping_pong)]` with auto-swap over N frames, explicit swap, and several runs in
/// the same frame (`RunManual` + 3 triggers) swapping between them.
#[prism_test]
fn ping_pong_counter(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<PpInc>();
    let c = gpu.assets(|g: &mut GpuAssets| g.double_buffer(vec![0u32; 300]));
    let runs = gpu.buffer(vec![0u32; 1]);
    let job = gpu.spawn((
        PpInc {
            c: c.clone(),
            runs: runs.clone(),
        },
        Dispatch::per_element(c.front()),
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.update_n(40);
    gpu.world_mut().entity_mut(job).insert(Paused);
    gpu.update_n(3);
    let r = gpu.read(&runs)[0];
    assert!(r >= 30, "ran only {r} times");
    assert_eq!(gpu.read(c.front()), vec![r; 300]);
    assert_eq!(gpu.read(c.back()), vec![r - 1; 300]);
    println!("PASS DoubleBuffer: {r} runs, front = {r}, back = {}", r - 1);

    // Explicit swap: the front becomes the side holding r - 1.
    c.swap();
    gpu.update_n(2);
    assert_eq!(gpu.read(c.front()), vec![r - 1; 300]);
    c.swap();
    gpu.update_n(2);

    // RunManual: 3 triggers → 3 dispatches in the same frame, swapping between them.
    gpu.world_mut()
        .entity_mut(job)
        .remove::<(Paused, RunEvery)>()
        .insert(RunManual);
    wait_ready(gpu, job, "PpInc manual");
    gpu.update_n(5);
    assert_eq!(gpu.read(&runs)[0], r, "RunManual ran without a trigger");
    for _ in 0..3 {
        trigger(gpu, job);
    }
    gpu.update_n(3);
    assert_eq!(gpu.read(&runs)[0], r + 3);
    assert_eq!(gpu.read(c.front()), vec![r + 3; 300]);
    println!(
        "PASS DoubleBuffer: explicit swap and 3 runs in the same frame (front = {})",
        r + 3
    );
}

/// E2_SEQ: 1D Jacobi (dynamic init step + 40 iterations with `.swap`) matches the CPU.
#[prism_test]
fn sequence_jacobi_matches_cpu(gpu: &mut GpuTestContext) {
    const N: usize = 256;
    const ITERS: u32 = 40;
    gpu.add_kernel::<Jacobi>();
    let b_cpu: Vec<f32> = (0..N).map(|i| ((i as f32) * 0.37).sin()).collect();
    let b = gpu.buffer(b_cpu.clone());
    let x = gpu.assets(|g: &mut GpuAssets| g.double_buffer(vec![0.0f32; N]));
    let seed = load_kernel_asset(gpu.world_mut(), "shaders/dyn_seed.wesl");
    let seq = ComputeSequence::new("jacobi")
        .step_labeled(
            "seed",
            ComputeJob::new(seed).bind("b", &b).bind_double("x", &x),
            Dispatch::per_element(&b),
        )
        .swap(&x)
        .repeat(ITERS, |s, _| {
            s.step(
                Jacobi {
                    x: x.clone(),
                    b: b.clone(),
                },
                Dispatch::per_element(&b),
            )
            .swap(&x)
        });
    assert_eq!(seq.len(), ITERS as usize + 1);
    let e = gpu.spawn((seq, RunManual, PipelinePolicy::BlockOnFirstUse));
    wait_ready(gpu, e, "the sequence");
    trigger(gpu, e);
    // 41 swaps: the front moves to side 1.
    let xs = x.clone();
    gpu.update_until("the sequence to run", 300, move |_| {
        xs.swap_state().front_index() == 1
    });
    let got = gpu.read(x.front());

    let mut cur: Vec<f32> = b_cpu.iter().map(|v| 0.25 * v).collect();
    for _ in 0..ITERS {
        let next: Vec<f32> = (0..N)
            .map(|i| {
                let l = if i > 0 { cur[i - 1] } else { 0.0 };
                let r = if i + 1 < N { cur[i + 1] } else { 0.0 };
                0.5 * (l + r + b_cpu[i])
            })
            .collect();
        cur = next;
    }
    let max_err = got
        .iter()
        .zip(&cur)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(max_err < 1e-4, "max error {max_err}");
    println!("PASS ComputeSequence: Jacobi {ITERS} iterations == CPU (max error {max_err:e})");

    // Per-step timings (if the device supports timestamp queries).
    gpu.world_mut()
        .entity_mut(e)
        .remove::<RunManual>()
        .insert(RunEvery::Frame);
    gpu.world_mut().insert_resource(PrismTimingSettings {
        enabled: true,
        diagnostics: false,
    });
    let mut timing = None;
    gpu.update_until("timings", 200, |w| {
        let t = w.resource::<PrismTimings>();
        if t.supported == Some(false) {
            return true;
        }
        timing = t.get("jacobi/jacobi").map(|n| n.runs);
        timing.is_some()
    });
    match timing {
        Some(runs) => {
            assert_eq!(runs, ITERS);
            println!("PASS ComputeSequence: per-step timings (jacobi/jacobi × {runs})");
        }
        None => println!("SKIP per-step timings: no TIMESTAMP_QUERY"),
    }
}

#[derive(Resource, Default)]
struct FixedCount(u32);

/// Pauses or resumes the job. The pause takes effect at the next frame's extraction.
fn set_paused(gpu: &mut GpuTestContext, job: Entity, paused: bool) {
    let mut e = gpu.world_mut().entity_mut(job);
    if paused {
        e.insert(Paused);
    } else {
        e.remove::<Paused>();
    }
}

/// E2_RUN: `FixedHz(30)` runs 30×/s of virtual time; `Fixed` follows `FixedUpdate`.
///
/// Deterministic (prism-3xc.18): the clock is a fixed step per frame (`TimeUpdateStrategy`), not
/// the wall clock, so a frame that the machine load makes slow still advances virtual time by 1/60
/// s. The job is paused around the readbacks, whose latency in frames varies with the load, so the
/// counters describe exactly the frames of the window.
#[prism_test]
fn fixed_hz_and_fixed(gpu: &mut GpuTestContext) {
    const FRAMES: u32 = 120; // 2 s of virtual time
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ));
    let (k, n) = tick(gpu);
    let job = gpu.spawn((
        k,
        Dispatch::threads(1),
        RunEvery::FixedHz(30.0),
        PipelinePolicy::BlockOnFirstUse,
    ));
    wait_ready(gpu, job, "FixedHz");
    set_paused(gpu, job, true);
    gpu.update_n(3);
    let c0 = gpu.read(&n)[0];
    set_paused(gpu, job, false);
    gpu.update_n(FRAMES);
    set_paused(gpu, job, true);
    gpu.update_n(3);
    let c1 = gpu.read(&n)[0];
    let runs = c1 - c0;
    // 30 Hz over 120 frames of 1/60 s is exactly 60 runs; ±2 for the accumulator's rounding at
    // the window's ends.
    assert!(
        runs.abs_diff(60) <= 2,
        "FixedHz(30): {runs} runs in {FRAMES} frames of 1/60 s (want 60)"
    );
    println!("PASS RunEvery::FixedHz(30): {runs} runs in {FRAMES} frames of 1/60 s");

    gpu.world_mut().entity_mut(job).insert(RunEvery::Fixed);
    gpu.world_mut().init_resource::<FixedCount>();
    gpu.app()
        .add_systems(FixedUpdate, |mut c: ResMut<FixedCount>| c.0 += 1);
    gpu.update_n(3);
    let c0 = gpu.read(&n)[0];
    let f0 = gpu.world().resource::<FixedCount>().0;
    set_paused(gpu, job, false);
    gpu.update_n(FRAMES);
    let f1 = gpu.world().resource::<FixedCount>().0;
    set_paused(gpu, job, true);
    gpu.update_n(3);
    let c1 = gpu.read(&n)[0];
    let (gpu_runs, fixed_runs) = (c1 - c0, f1 - f0);
    // The default fixed step is 64 Hz: 120 frames of 1/60 s hold about 128 ticks.
    assert!(
        gpu_runs.abs_diff(fixed_runs) <= 1 && fixed_runs > 100,
        "Fixed: {gpu_runs} runs for {fixed_runs} FixedUpdate"
    );
    println!("PASS RunEvery::Fixed: {gpu_runs} runs for {fixed_runs} FixedUpdate");
}

/// E2_RUN: `RunOnChange` runs on creation, when the component changes and when a bound buffer is
/// modified on the CPU — and only then.
#[prism_test]
fn run_on_change_only_on_change(gpu: &mut GpuTestContext) {
    let (k, n) = tick(gpu);
    let input = k.input.clone();
    let job = gpu.spawn((
        k,
        Dispatch::threads(1),
        RunOnChange,
        PipelinePolicy::BlockOnFirstUse,
    ));
    wait_ready(gpu, job, "RunOnChange");
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 1, "should run only on creation");
    gpu.world_mut().get_mut::<Tick>(job).unwrap().v = UVec4::ONE;
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 2, "component change");
    gpu.assets(|g: &mut GpuAssets| g.write_range(&input, 0, &[7u32]));
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 3, "bound buffer change");
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 3, "no change, no run");
    println!("PASS RunOnChange: 3 runs (creation, component, buffer) in 80+ frames");
}

/// E2_RUN: `RunManual` only runs with `GpuCommands::trigger`, once per trigger.
#[prism_test]
fn run_manual_trigger(gpu: &mut GpuTestContext) {
    let (k, n) = tick(gpu);
    let job = gpu.spawn((
        k,
        Dispatch::threads(1),
        RunManual,
        PipelinePolicy::BlockOnFirstUse,
    ));
    wait_ready(gpu, job, "RunManual");
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 0);
    trigger(gpu, job);
    trigger(gpu, job);
    gpu.update_n(10);
    assert_eq!(gpu.read(&n)[0], 2);
    gpu.update_n(10);
    assert_eq!(gpu.read(&n)[0], 2);
    trigger(gpu, job);
    gpu.update_n(5);
    assert_eq!(gpu.read(&n)[0], 3);
    println!("PASS RunManual: only runs on trigger (2 + 1 triggers → 3 runs)");
}

/// Wave 3 fix (prism_std): a `GpuAlgorithm` recorded before the shader loaded was dropped (or, with
/// several kernels, ran only partially). Now the whole algorithm is deferred until it is ready and
/// runs once, atomically, in recording order.
#[prism_test]
fn gpu_algorithm_deferred_until_shader_ready(gpu: &mut GpuTestContext) {
    gpu.app().add_gpu_algorithm::<TwoTags>();
    let buf = gpu.buffer(vec![0u32; 8]);
    {
        let w = gpu.world_mut();
        let mut st = SystemState::<GpuCommands>::new(w);
        let mut cmds = st.get_mut(w).expect("GpuCommands");
        // No warm-up: the `append.wesl` shader has not loaded yet.
        cmds.run(TwoTags { log: buf.clone() });
        cmds.dispatch(Append {
            log: buf.clone(),
            tag: UVec4::splat(3),
        })
        .threads(1);
        st.apply(w);
    }
    let frames = gpu.update_until("the deferred commands", 600, |w| {
        w.resource::<GpuCommandQueue>().is_empty()
    });
    let log = gpu.read(&buf);
    assert_eq!(&log[..4], &[3, 1, 2, 3], "{log:?}");
    println!("PASS GpuAlgorithm deferred {frames} frames until the shader loaded: {log:?}");
}
