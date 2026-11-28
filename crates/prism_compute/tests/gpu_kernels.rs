//! GPU tests of `prism_compute` (a single headless `App` with several scenarios):
//!
//! 1. **order**: two kernels in `FrameStart`, `Consume` reads what `Produce` wrote in the same
//!    frame (uniform tick, updated every frame). Pair 1 by spawn order; pair 2 with `JobOrder`
//!    reversing the spawn order.
//! 2. **per_element + RunOnce + Paused**: `RunOnce` runs exactly once (and becomes `Paused`), a
//!    `Paused` job never runs, and `per_element` follows a buffer `resize`. The kernel uses
//!    `override WG` with default 16 and `constants(WG = 64)`.
//! 3. **per-view**: an `AfterPrepass` job without `#[view]` + `RunOnce` runs once per frame, not
//!    per camera (2 cameras → 1; prism-aov.37), and a `FrameEnd` + `RunOnce` runs 1×, counted with
//!    `atomicAdd`.
//! 4. **variant**: `#[variant] double: bool` + `#[variant] mode: Mode` (`GpuType` enum); changing
//!    the component switches the pipeline and the result.
//! 5. **mismatch**: hand-declared bindings with the wrong stride → `ShaderError` +
//!    `JobStatus::Error` without panicking, and the other jobs keep going.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP` and passes.
//!
//!   cargo test -p prism_compute --test gpu_kernels

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::prelude::*;
use prism_gpu::prelude::*;
use prism_shader::ShaderError;

const N: usize = 1000;

// ---------------------------------------------------------------------------
// Kernels
// ---------------------------------------------------------------------------

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/produce.wesl", entry = "main")]
struct Produce {
    #[storage(write)]
    a: GpuBuffer<u32>,
    #[uniform]
    tick: UVec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/consume.wesl", entry = "main")]
struct Consume {
    #[storage(read)]
    a: GpuBuffer<u32>,
    #[storage(write)]
    out: GpuBuffer<u32>,
    #[uniform]
    tick: UVec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fill.wesl", entry = "main", constants(WG = 64))]
struct Fill {
    #[storage(read_write)]
    data: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/count_views.wesl", entry = "main")]
struct CountViews {
    #[storage(read_write, atomic)]
    counter: GpuBuffer<u32>,
}

#[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq)]
#[gpu(module = "ktest::modes")]
#[repr(u32)]
enum Mode {
    A = 0,
    B = 5,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/variant_k.wesl", entry = "main")]
struct VariantK {
    #[storage(write)]
    out: GpuBuffer<u32>,
    #[variant]
    double: bool,
    #[variant]
    mode: Mode,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/mismatch.wesl", entry = "main")]
struct Mismatch {
    #[storage(read)]
    data: GpuBuffer<u32>,
    #[storage(write)]
    out: GpuBuffer<u32>,
}

// ---------------------------------------------------------------------------
// Test state
// ---------------------------------------------------------------------------

#[derive(Component)]
enum Tag {
    Order1,
    Order2,
    FillOnce,
    FillPaused,
    FillEvery,
    ViewCount,
    EndCount,
    Variant,
}

#[derive(Resource)]
struct Bufs {
    fill_every: GpuBuffer<u32>,
    fill_once_job: Entity,
    mismatch_job: Entity,
    variant_job: Entity,
    produce_job: Entity,
}

#[derive(Resource, Default)]
struct Progress {
    order1: bool,
    order2: bool,
    once_since: Option<u32>,
    once_ok: bool,
    resized_at: Option<u32>,
    resize_ok: bool,
    views_since: Option<u32>,
    views_ok: bool,
    variant_first: bool,
    variant_switched_at: Option<u32>,
    variant_ok: bool,
    mismatch_error: Option<String>,
    mismatch_status: bool,
    paused_zero: bool,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    // 1. order
    let mk_pair = |gpu: &mut GpuAssets| {
        (
            gpu.buffer_uninit::<u32>(N as u64),
            gpu.buffer_uninit::<u32>(2 * N as u64),
        )
    };
    let (a1, out1) = mk_pair(&mut gpu);
    let produce_job = commands
        .spawn((
            Produce {
                a: a1.clone(),
                tick: UVec4::ZERO,
            },
            Dispatch::per_element(&a1),
            RunEvery::Frame,
        ))
        .id();
    commands.spawn((
        Consume {
            a: a1.clone(),
            out: out1.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&a1),
    ));
    commands.spawn((CpuMirror::new(&out1), Tag::Order1));

    let (a2, out2) = mk_pair(&mut gpu);
    // Reversed spawn order; JobOrder puts Produce first.
    commands.spawn((
        Consume {
            a: a2.clone(),
            out: out2.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&a2),
        JobOrder(1),
    ));
    commands.spawn((
        Produce {
            a: a2.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&a2),
        JobOrder(-1),
    ));
    commands.spawn((CpuMirror::new(&out2), Tag::Order2));

    // 2. per_element + RunOnce + Paused
    let once = gpu.buffer(vec![0u32; N]);
    let fill_once_job = commands
        .spawn((
            Fill { data: once.clone() },
            Dispatch::per_element(&once),
            RunOnce,
            PipelinePolicy::BlockOnFirstUse,
        ))
        .id();
    commands.spawn((CpuMirror::new(&once), Tag::FillOnce));
    let paused = gpu.buffer(vec![0u32; N]);
    commands.spawn((
        Fill {
            data: paused.clone(),
        },
        Dispatch::per_element(&paused),
        RunEvery::Frame,
        Paused,
    ));
    commands.spawn((CpuMirror::new(&paused), Tag::FillPaused));
    let every = gpu.buffer(vec![0u32; 100]);
    commands.spawn((
        Fill {
            data: every.clone(),
        },
        Dispatch::per_element(&every),
        RunEvery::Frame,
    ));
    commands.spawn((CpuMirror::new(&every), Tag::FillEvery));

    // 3. per-view
    let view_counter = gpu.counter();
    commands.spawn((
        CountViews {
            counter: view_counter.clone(),
        },
        Dispatch::threads(1),
        GpuStage::AfterPrepass,
        RunOnce,
    ));
    commands.spawn((CpuMirror::new(&view_counter), Tag::ViewCount));
    let end_counter = gpu.counter();
    commands.spawn((
        CountViews {
            counter: end_counter.clone(),
        },
        Dispatch::threads(1),
        GpuStage::FrameEnd,
        RunOnce,
    ));
    commands.spawn((CpuMirror::new(&end_counter), Tag::EndCount));
    for i in 0..2 {
        let target = gpu.images().add(Image::new_target_texture(
            64,
            64,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        commands.spawn((
            Camera3d::default(),
            Camera {
                order: i,
                ..default()
            },
            RenderTarget::Image(target.into()),
        ));
    }

    // 4. variant
    let vout = gpu.buffer(vec![0u32; 3]);
    let variant_job = commands
        .spawn((
            VariantK {
                out: vout.clone(),
                double: false,
                mode: Mode::A,
            },
            Dispatch::threads(1),
        ))
        .id();
    commands.spawn((CpuMirror::new(&vout), Tag::Variant));

    // 5. mismatch
    let mdata = gpu.buffer(vec![1u32; 64]);
    let mout = gpu.buffer(vec![0u32; 64]);
    let mismatch_job = commands
        .spawn((
            Mismatch {
                data: mdata,
                out: mout.clone(),
            },
            Dispatch::per_element(&mout),
        ))
        .id();

    commands.insert_resource(Bufs {
        fill_every: every,
        fill_once_job,
        mismatch_job,
        variant_job,
        produce_job,
    });
}

/// Updates the tick (uniform) of every Produce/Consume: changes the component every frame.
fn tick(mut frame: Local<u32>, mut p: Query<&mut Produce>, mut c: Query<&mut Consume>) {
    *frame += 1;
    let t = UVec4::new(*frame, 0, 0, 0);
    for mut k in &mut p {
        k.tick = t;
    }
    for mut k in &mut c {
        k.tick = t;
    }
}

fn order_ok(v: &[u32]) -> bool {
    v.len() == 2 * N && v[N] > 3 && (0..N).all(|i| v[i] == v[N + i])
}

#[allow(clippy::too_many_arguments)]
fn check(
    mut frame: Local<u32>,
    mut progress: ResMut<Progress>,
    bufs: Option<Res<Bufs>>,
    mirrors: Query<(&CpuMirror<u32>, &Tag)>,
    jobs: Query<(&JobStatus, Has<RunOnce>, Has<Paused>)>,
    mut variant: Query<&mut VariantK>,
    mut errors: MessageReader<ShaderError>,
    mut gpu: GpuAssets,
    device: Option<Res<prism_bevy_compat::render::RenderDevice>>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    let f = *frame;
    if device.is_none() && f > 300 {
        println!("SKIP (no RenderDevice after 300 frames)");
        exit.write(AppExit::Success);
        return;
    }
    let Some(bufs) = bufs else { return };
    let p = &mut *progress;
    for e in errors.read() {
        if e.0.message.contains("`data`") {
            p.mismatch_error = Some(e.0.to_string());
        }
    }
    if let Ok((s, _, _)) = jobs.get(bufs.mismatch_job) {
        p.mismatch_status = s.is_error();
    }

    for (m, tag) in &mirrors {
        let Some(v) = m.latest() else { continue };
        match tag {
            Tag::Order1 => p.order1 |= order_ok(v),
            Tag::Order2 => p.order2 |= order_ok(v),
            Tag::FillOnce => {
                let done = jobs
                    .get(bufs.fill_once_job)
                    .is_ok_and(|(_, once, paused)| !once && paused);
                if v.iter().all(|&x| x == 1) && done {
                    let since = *p.once_since.get_or_insert(f);
                    if f >= since + 30 {
                        p.once_ok = true;
                    }
                } else if p.once_since.is_some() {
                    println!("FAIL: RunOnce ran again / data changed: {:?}", &v[..4]);
                    p.once_since = None;
                    p.once_ok = false;
                }
            }
            Tag::FillPaused => p.paused_zero = v.iter().all(|&x| x == 0),
            Tag::FillEvery => match p.resized_at {
                None if v.len() == 100 && v.iter().all(|&x| x > 0) => {
                    gpu.resize(&bufs.fill_every, 300);
                    p.resized_at = Some(f);
                }
                Some(at) if f > at + 5 && v.len() == 300 && v.iter().all(|&x| x > 0) => {
                    p.resize_ok = true;
                }
                _ => {}
            },
            Tag::ViewCount | Tag::EndCount => {}
            Tag::Variant => {
                if !p.variant_first && v == [100, 0, 5] {
                    p.variant_first = true;
                    if let Ok(mut k) = variant.get_mut(bufs.variant_job) {
                        k.double = true;
                        k.mode = Mode::B;
                    }
                    p.variant_switched_at = Some(f);
                } else if p.variant_first && v == [205, 7, 5] {
                    p.variant_ok = true;
                }
            }
        }
    }
    let view = mirrors
        .iter()
        .find(|(_, t)| matches!(t, Tag::ViewCount))
        .and_then(|(m, _)| m.latest().map(|v| v[0]));
    let end = mirrors
        .iter()
        .find(|(_, t)| matches!(t, Tag::EndCount))
        .and_then(|(m, _)| m.latest().map(|v| v[0]));
    if view == Some(1) && end == Some(1) {
        let since = *p.views_since.get_or_insert(f);
        p.views_ok = f >= since + 30;
    } else if view.is_some_and(|v| v > 1) || end.is_some_and(|v| v > 1) {
        println!("FAIL: per-view count {view:?}, FrameEnd {end:?}");
        p.views_since = None;
        p.views_ok = false;
    }

    let produce_ready = jobs
        .get(bufs.produce_job)
        .is_ok_and(|(s, _, _)| s.is_ready());
    let results = [
        ("order A→B in FrameStart (spawn order)", p.order1),
        (
            "order A→B in FrameStart (JobOrder against the spawn order)",
            p.order2,
        ),
        (
            "JobStatus::Ready synced from the render world",
            produce_ready,
        ),
        (
            "per_element + RunOnce runs exactly 1× (and becomes Paused)",
            p.once_ok,
        ),
        ("Paused does not run", p.paused_zero && p.once_ok),
        ("per_element follows resize (100 → 300)", p.resize_ok),
        (
            "per-view stage without #[view]: 2 cameras → 1 run; FrameEnd → 1",
            p.views_ok,
        ),
        (
            "#[variant] bool + GpuType enum switches the pipeline",
            p.variant_ok,
        ),
        (
            "mismatch Rust↔shader → ShaderError + JobStatus::Error",
            p.mismatch_error.is_some() && p.mismatch_status,
        ),
    ];
    let all = results.iter().all(|(_, ok)| *ok);
    if all || f > 1500 {
        println!();
        for (name, ok) in results {
            println!("{} {name}", if ok { "PASS" } else { "FAIL" });
        }
        if let Some(e) = &p.mismatch_error {
            println!("\n--- mismatch ShaderError ---\n{e}");
        }
        if all {
            println!("PASS (frame {f})");
            exit.write(AppExit::Success);
        } else {
            println!("FAIL (timeout at frame {f})");
            exit.write(AppExit::error());
        }
    }
}

// ---------------------------------------------------------------------------
// main (harness = false)
// ---------------------------------------------------------------------------

static RENDERER_READY: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::env::var_os("PRISM_SKIP_GPU").is_some() {
        println!("SKIP (PRISM_SKIP_GPU)");
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(run));
    match result {
        Ok(AppExit::Success) => {}
        Ok(AppExit::Error(code)) => std::process::exit(code.get().into()),
        Err(_) if !RENDERER_READY.load(Ordering::SeqCst) => {
            println!("SKIP (no GPU adapter)");
        }
        Err(e) => std::panic::resume_unwind(e),
    }
}

fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .disable::<WinitPlugin>(),
        ScheduleRunnerPlugin::run_loop(Duration::from_millis(2)),
        PrismComputePlugin,
    ))
    .insert_resource(prism_shader::PrismShaderSettings { mirror_dir: None })
    .register_gpu_enum::<Mode>()
    .add_kernel::<Produce>()
    .add_kernel::<Consume>()
    .add_kernel::<Fill>()
    .add_kernel::<CountViews>()
    .add_kernel::<VariantK>()
    .add_kernel::<Mismatch>()
    .init_resource::<Progress>()
    .add_systems(PreStartup, || RENDERER_READY.store(true, Ordering::SeqCst))
    .add_systems(Startup, setup)
    .add_systems(Update, (tick, check));
    if app
        .get_sub_app(prism_bevy_compat::schedule::RenderApp)
        .is_none()
    {
        println!("SKIP (no RenderApp)");
        return AppExit::Success;
    }
    let (module, src) = <Consume as Kernel>::generated_module();
    println!("==== {module} ====\n{src}");
    app.run()
}
