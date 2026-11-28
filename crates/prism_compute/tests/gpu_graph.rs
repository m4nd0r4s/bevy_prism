//! GPU tests of the graph (Phase 2, wave 1), in a single headless `App`:
//!
//! 1. **DAG**: `Consume` created before `Produce`, without `JobOrder`: the graph puts the producer
//!    first (same tick on both halves of the output buffer = same frame).
//! 2. **Interleaved render system**: `Produce` writes `a`, a user render system copies `a → b`
//!    (`copy_buffer_to_buffer`), `Consume` reads `b`; reversed spawn order.
//! 3. **Per-view bindings**: a kernel with `#[view]` + `#[view(depth)]` without `GpuStage`
//!    (inferred `AfterPrepass`) runs once per camera and reads the viewport and depth width **of
//!    its own camera** (64 and 96 px).
//! 4. **Indirect**: `Reset` zeroes the arguments, `Count` (with `GpuOrder::after("reset")`) counts
//!    the even values with `atomicAdd`, `Fill` is dispatched with `Dispatch::indirect` — reversed
//!    spawn order.
//! 5. **Fold**: `Dispatch::threads(65535 * 64 + 1000)` (> 65535 workgroups) folded into Y; the
//!    shader uses `bevy_prism::dispatch::linear_index` and counts exactly N threads.
//! 6. **Timings**: enabled at frame 60; some node with time > 0 if the device supports timestamp
//!    queries (otherwise `SKIP`). The main-world `PrismGraph` and the DOT are printed.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP` and passes.
//!
//!   cargo test -p prism_compute --test gpu_graph

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::RenderTarget;
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use prism_bevy_compat::render::{RenderContext, TextureFormat};
use prism_compute::prelude::*;
use prism_gpu::prelude::*;

const N: usize = 1000;
const FOLD_N: u32 = 65_535 * 64 + 1000;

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
#[kernel(shader = "shaders/view_probe.wesl")]
struct ViewProbe {
    #[storage(read_write, atomic)]
    out: GpuBuffer<u32>,
    #[view]
    view: ViewBinding,
    #[view(depth)]
    depth: ViewBinding,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/args_reset.wesl")]
struct ArgsReset {
    #[storage(read_write, atomic)]
    args: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/args_count.wesl")]
struct ArgsCount {
    #[storage(read)]
    input: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    args: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/indirect_fill.wesl")]
struct IndirectFill {
    #[storage(write)]
    out: GpuBuffer<u32>,
    #[uniform]
    tick: UVec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fold_count.wesl")]
struct FoldCount {
    #[storage(read_write, atomic)]
    counter: GpuBuffer<u32>,
    #[uniform]
    n: UVec4,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Tag {
    Dag,
    Sys,
    View,
    Indirect,
    Fold,
}

/// Buffers created in `build` (the render system captures them).
#[derive(Resource, Clone)]
struct SysBufs {
    a: GpuBuffer<u32>,
    b: GpuBuffer<u32>,
    out: GpuBuffer<u32>,
}

#[derive(Resource, Default)]
struct Progress {
    dag: bool,
    sys: bool,
    view: bool,
    indirect: bool,
    indirect_order: bool,
    fold: bool,
    graph_order: bool,
    timings: Option<bool>,
    dot_printed: bool,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, sys: Res<SysBufs>) {
    // 1. DAG: consumer first.
    let a = gpu.buffer_uninit::<u32>(N as u64);
    let out = gpu.buffer_uninit::<u32>(2 * N as u64);
    commands.spawn((
        Consume {
            a: a.clone(),
            out: out.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&a),
        GpuLabel::new("dag_consume"),
    ));
    commands.spawn((
        Produce {
            a: a.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&a),
        GpuLabel::new("dag_produce"),
    ));
    commands.spawn((CpuMirror::new(&out), Tag::Dag));

    // 2. Interleaved render system: Consume(b) created before Produce(a).
    commands.spawn((
        Consume {
            a: sys.b.clone(),
            out: sys.out.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&sys.b),
        GpuLabel::new("sys_consume"),
    ));
    commands.spawn((
        Produce {
            a: sys.a.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::per_element(&sys.a),
        GpuLabel::new("sys_produce"),
    ));
    commands.spawn((CpuMirror::new(&sys.out), Tag::Sys));

    // 3. Per-view (inferred stage).
    let vout = gpu.buffer(vec![0u32; 9]);
    commands.spawn((
        ViewProbe {
            out: vout.clone(),
            view: ViewBinding,
            depth: ViewBinding,
        },
        Dispatch::threads(1),
        RunOnce,
        GpuLabel::new("view_probe"),
    ));
    commands.spawn((CpuMirror::new(&vout), Tag::View));
    for (i, (w, h)) in [(64u32, 64u32), (96, 48)].into_iter().enumerate() {
        let target = gpu.images().add(Image::new_target_texture(
            w,
            h,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        commands.spawn((
            Camera3d::default(),
            Camera {
                order: i as isize,
                ..default()
            },
            RenderTarget::Image(target.into()),
            DepthPrepass,
            Msaa::Off,
        ));
    }

    // 4. Indirect, fully reversed spawn order.
    let input = gpu.buffer((0..100u32).collect::<Vec<_>>());
    let args = gpu.indirect_counter();
    let fill_out = gpu.buffer(vec![0u32; 100]);
    commands.spawn((
        IndirectFill {
            out: fill_out.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::indirect(&args, 0),
        GpuLabel::new("fill"),
    ));
    commands.spawn((
        ArgsCount {
            input: input.clone(),
            args: args.clone(),
        },
        Dispatch::per_element(&input),
        GpuOrder::after("reset"),
        GpuLabel::new("count"),
    ));
    commands.spawn((
        ArgsReset { args },
        Dispatch::threads(1),
        GpuLabel::new("reset"),
    ));
    commands.spawn((CpuMirror::new(&fill_out), Tag::Indirect));

    // 5. Fold > 65535 workgroups.
    let counter = gpu.counter();
    commands.spawn((
        FoldCount {
            counter: counter.clone(),
            n: UVec4::new(FOLD_N, 0, 0, 0),
        },
        Dispatch::threads(FOLD_N),
        RunOnce,
        PipelinePolicy::BlockOnFirstUse,
    ));
    commands.spawn((CpuMirror::new(&counter), Tag::Fold));
}

fn tick(
    mut frame: Local<u32>,
    mut p: Query<&mut Produce>,
    mut c: Query<&mut Consume>,
    mut f: Query<&mut IndirectFill>,
) {
    *frame += 1;
    let t = UVec4::new(*frame, 0, 0, 0);
    for mut k in &mut p {
        k.tick = t;
    }
    for mut k in &mut c {
        k.tick = t;
    }
    for mut k in &mut f {
        k.tick = t;
    }
}

fn same_frame(v: &[u32]) -> bool {
    v.len() == 2 * N && v[N] > 3 && (0..N).all(|i| v[i] == v[N + i])
}

#[allow(clippy::too_many_arguments)]
fn check(
    mut frame: Local<u32>,
    mut p: ResMut<Progress>,
    mirrors: Query<(&CpuMirror<u32>, &Tag)>,
    graph: Res<PrismGraph>,
    timings: Res<PrismTimings>,
    mut timing_settings: ResMut<PrismTimingSettings>,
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
    if f == 60 {
        timing_settings.enabled = true;
        timing_settings.diagnostics = true;
    }
    for (m, tag) in &mirrors {
        let Some(v) = m.latest() else { continue };
        match tag {
            Tag::Dag => p.dag |= same_frame(v),
            Tag::Sys => p.sys |= same_frame(v),
            Tag::View => {
                if v[0] == 2 {
                    let mut pairs = [(v[1], v[2]), (v[3], v[4])];
                    pairs.sort();
                    p.view = pairs == [(64, 64), (96, 96)];
                    if !p.view {
                        println!("view: {:?}", &v[..5]);
                    }
                } else if v[0] > 2 {
                    println!("FAIL: ViewProbe ran {} times", v[0]);
                }
            }
            Tag::Indirect => {
                let first = v[0];
                p.indirect = first > 3
                    && v[..50].iter().all(|&x| x == first)
                    && v[50..].iter().all(|&x| x == 0);
            }
            Tag::Fold => p.fold |= v[0] == FOLD_N,
        }
    }

    // Order computed by the graph (main world).
    let rank = |l: &str| graph.find(l).map(|i| graph.plan(i).rank);
    if let (Some(r), Some(c), Some(fl), Some(dp), Some(dc), Some(sp), Some(cp), Some(sc)) = (
        rank("reset"),
        rank("count"),
        rank("fill"),
        rank("dag_produce"),
        rank("dag_consume"),
        rank("sys_produce"),
        rank("copy_a_to_b"),
        rank("sys_consume"),
    ) {
        p.indirect_order = r < c && c < fl;
        p.graph_order = dp < dc && sp < cp && cp < sc;
        if let Some(v) = graph.find("view_probe") {
            p.graph_order &= graph.plan(v).stage == GpuStage::AfterPrepass;
        }
        if !p.dot_printed && p.graph_order {
            p.dot_printed = true;
            println!("==== PrismGraph (frame {f}) ====\n{}", graph.to_dot());
            for d in graph.diagnostics() {
                println!("{d}");
            }
        }
    }
    if f > 60 {
        let measured = timings.nodes.iter().any(|n| n.gpu_ms > 0.0);
        if timings.supported == Some(false) || (timings.supported == Some(true) && measured) {
            p.timings = Some(true);
        }
    }

    let results = [
        (
            "DAG: producer before consumer (reversed spawn order, no JobOrder)",
            p.dag,
        ),
        ("render system interleaved between two kernels", p.sys),
        (
            "PrismGraph order (produce → copy → consume; view_probe in AfterPrepass)",
            p.graph_order,
        ),
        (
            "#[view] + #[view(depth)]: each camera reads its own data (64, 96)",
            p.view,
        ),
        (
            "Dispatch::indirect with args written by a kernel (reset → count → fill)",
            p.indirect && p.indirect_order,
        ),
        ("Dispatch::threads > 65535 workgroups folded into Y", p.fold),
        ("per-node GPU timings", p.timings == Some(true)),
    ];
    let all = results.iter().all(|(_, ok)| *ok);
    if all || f > 1500 {
        println!();
        for (name, ok) in results {
            println!("{} {name}", if ok { "PASS" } else { "FAIL" });
        }
        match timings.supported {
            Some(false) => println!("SKIP timings: device without TIMESTAMP_QUERY"),
            _ => {
                for n in &timings.nodes {
                    println!(
                        "  timing {:>12.4} ms  {:?}  {} (×{})",
                        n.gpu_ms, n.stage, n.name, n.runs
                    );
                }
            }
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

static RENDERER_READY: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::env::var_os("PRISM_SKIP_GPU").is_some() {
        println!("SKIP (PRISM_SKIP_GPU)");
        return;
    }
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(AppExit::Success) => {}
        Ok(AppExit::Error(code)) => std::process::exit(code.get().into()),
        Err(_) if !RENDERER_READY.load(Ordering::SeqCst) => println!("SKIP (no GPU adapter)"),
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
    .init_resource::<PrismTimingSettings>()
    .add_kernel::<Produce>()
    .add_kernel::<Consume>()
    .add_kernel::<ViewProbe>()
    .add_kernel::<ArgsReset>()
    .add_kernel::<ArgsCount>()
    .add_kernel::<IndirectFill>()
    .add_kernel::<FoldCount>()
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

    // Render system buffers, created up front in build.
    let bufs = {
        let world = app.world_mut();
        let mut state = SystemState::<GpuAssets>::new(world);
        let mut gpu = state.get_mut(world).expect("GpuAssets");
        let bufs = SysBufs {
            a: gpu.buffer_uninit::<u32>(N as u64),
            b: gpu.buffer_uninit::<u32>(N as u64),
            out: gpu.buffer_uninit::<u32>(2 * N as u64),
        };
        state.apply(world);
        bufs
    };
    let (a, b) = (bufs.a.clone(), bufs.b.clone());
    let copy = move |mut ctx: RenderContext, res: PrismResources| {
        let (Some(src), Some(dst)) = (res.buffer(&a), res.buffer(&b)) else {
            return;
        };
        let size = src.size().min(dst.size());
        ctx.command_encoder()
            .copy_buffer_to_buffer(src, 0, dst, 0, Some(size));
    };
    app.insert_resource(bufs.clone()).add_prism_render_system(
        copy.gpu_reads(&bufs.a)
            .gpu_writes(&bufs.b)
            .gpu_label("copy_a_to_b"),
    );
    let (module, src) = <ViewProbe as Kernel>::generated_module();
    println!("==== {module} ====\n{src}");
    app.run()
}
