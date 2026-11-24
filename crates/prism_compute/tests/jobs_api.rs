//! Testes de GPU da API de jobs (Fase 2, leva 2): `ComputeJob` dinâmico, `GpuCommands` +
//! `GpuAlgorithm`, `DoubleBuffer` (`#[storage(ping_pong)]`), `ComputeSequence` e os modos de
//! execução (`RunEvery::FixedHz`/`Fixed`, `RunOnChange`, `RunManual` + `trigger`).
//!
//! Sem adapter de GPU (ou com `PRISM_SKIP_GPU=1`) cada teste imprime `SKIP` e passa.
//!
//!   cargo test -p prism_compute --test jobs_api -- --nocapture

use std::sync::{Arc, Mutex};

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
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

/// E2_JOB: kernel dinâmico por nome (bind/set de uniform, membro e override) e nomes errados →
/// `ShaderError` com "você quis dizer".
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
    gpu.update_until("o ComputeJob", 600, |w| {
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
    println!("PASS ComputeJob dinâmico: bind/set por nome (uniform, membro, override)");

    // Nomes errados: binding e valor.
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
    gpu.update_until("os erros", 120, |w| {
        [bad_bind, bad_set]
            .iter()
            .all(|&e| w.entity(e).get::<JobStatus>().unwrap().is_error())
    });
    gpu.update_n(2);
    let errs = errors.lock().unwrap().clone();
    assert!(
        errs.iter()
            .any(|e| e.contains("ouptut") && e.contains("você quis dizer `output`?")),
        "{errs:#?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("factr") && e.contains("você quis dizer `factor`?")),
        "{errs:#?}"
    );
    println!("PASS ComputeJob: nome errado → ShaderError com \"você quis dizer\"");
}

#[derive(Resource)]
struct Log {
    buf: GpuBuffer<u32>,
    frames: u32,
}

/// Dois dispatches gravados por um `GpuAlgorithm`.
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

/// E2_CMD: comandos gravados por dois sistemas (um via `GpuAlgorithm`) rodam na ordem de
/// gravação, um frame cada.
#[prism_test]
fn gpu_commands_order_across_systems(gpu: &mut GpuTestContext) {
    gpu.app().add_gpu_algorithm::<TwoTags>();
    gpu.add_kernel::<Append>();
    // Aquece o pipeline (e a validação) do kernel.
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
        "PASS GpuCommands: ordem de gravação entre dois sistemas ({:?})",
        &log[1..10]
    );
}

/// E2_DBL: `#[storage(ping_pong)]` com auto-swap ao longo de N frames, troca explícita, e várias
/// execuções no mesmo frame (`RunManual` + 3 disparos) trocando entre elas.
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
    assert!(r >= 30, "rodou só {r} vezes");
    assert_eq!(gpu.read(c.front()), vec![r; 300]);
    assert_eq!(gpu.read(c.back()), vec![r - 1; 300]);
    println!(
        "PASS DoubleBuffer: {r} execuções, frente = {r}, trás = {}",
        r - 1
    );

    // Troca explícita: a frente passa a ser o lado com r - 1.
    c.swap();
    gpu.update_n(2);
    assert_eq!(gpu.read(c.front()), vec![r - 1; 300]);
    c.swap();
    gpu.update_n(2);

    // RunManual: 3 disparos → 3 dispatches no mesmo frame, com troca entre eles.
    gpu.world_mut()
        .entity_mut(job)
        .remove::<(Paused, RunEvery)>()
        .insert(RunManual);
    wait_ready(gpu, job, "PpInc manual");
    gpu.update_n(5);
    assert_eq!(gpu.read(&runs)[0], r, "RunManual rodou sem disparo");
    for _ in 0..3 {
        trigger(gpu, job);
    }
    gpu.update_n(3);
    assert_eq!(gpu.read(&runs)[0], r + 3);
    assert_eq!(gpu.read(c.front()), vec![r + 3; 300]);
    println!(
        "PASS DoubleBuffer: troca explícita e 3 execuções no mesmo frame (frente = {})",
        r + 3
    );
}

/// E2_SEQ: Jacobi 1D (passo dinâmico de inicialização + 40 iterações com `.swap`) igual à CPU.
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
    wait_ready(gpu, e, "a sequência");
    trigger(gpu, e);
    // 41 trocas: a frente muda para o lado 1.
    let xs = x.clone();
    gpu.update_until("a sequência rodar", 300, move |_| {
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
    assert!(max_err < 1e-4, "erro máximo {max_err}");
    println!("PASS ComputeSequence: Jacobi {ITERS} iterações == CPU (erro máx. {max_err:e})");

    // Timings por passo (se o device suportar timestamp queries).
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
            println!("PASS ComputeSequence: timings por passo (jacobi/jacobi × {runs})");
        }
        None => println!("SKIP timings por passo: sem TIMESTAMP_QUERY"),
    }
}

fn elapsed(gpu: &GpuTestContext) -> f64 {
    gpu.world().resource::<Time>().elapsed_secs_f64()
}

#[derive(Resource, Default)]
struct FixedCount(u32);

/// E2_RUN: `FixedHz(30)` roda ~30×/s; `Fixed` acompanha o `FixedUpdate`.
#[prism_test]
fn fixed_hz_and_fixed(gpu: &mut GpuTestContext) {
    let (k, n) = tick(gpu);
    let job = gpu.spawn((
        k,
        Dispatch::threads(1),
        RunEvery::FixedHz(30.0),
        PipelinePolicy::BlockOnFirstUse,
    ));
    wait_ready(gpu, job, "FixedHz");
    let c0 = gpu.read(&n)[0];
    let t0 = elapsed(gpu);
    gpu.update_until("2 s", 1_000_000, |w| {
        std::thread::sleep(std::time::Duration::from_millis(2));
        w.resource::<Time>().elapsed_secs_f64() >= t0 + 2.0
    });
    let c1 = gpu.read(&n)[0];
    let t1 = elapsed(gpu);
    let rate = f64::from(c1 - c0) / (t1 - t0);
    assert!((22.0..=38.0).contains(&rate), "FixedHz(30): {rate:.1} Hz");
    println!("PASS RunEvery::FixedHz(30): {rate:.1} execuções/s");

    gpu.world_mut().entity_mut(job).insert(RunEvery::Fixed);
    gpu.world_mut().init_resource::<FixedCount>();
    gpu.app()
        .add_systems(FixedUpdate, |mut c: ResMut<FixedCount>| c.0 += 1);
    gpu.update_n(3);
    let c0 = gpu.read(&n)[0];
    let f0 = gpu.world().resource::<FixedCount>().0;
    let t0 = elapsed(gpu);
    gpu.update_until("1 s", 1_000_000, |w| {
        std::thread::sleep(std::time::Duration::from_millis(2));
        w.resource::<Time>().elapsed_secs_f64() >= t0 + 1.0
    });
    let c1 = gpu.read(&n)[0];
    let f1 = gpu.world().resource::<FixedCount>().0;
    let (gpu_runs, fixed_runs) = (c1 - c0, f1 - f0);
    assert!(
        gpu_runs.abs_diff(fixed_runs) <= 4 && fixed_runs > 30,
        "Fixed: {gpu_runs} execuções para {fixed_runs} FixedUpdate"
    );
    println!("PASS RunEvery::Fixed: {gpu_runs} execuções para {fixed_runs} FixedUpdate");
}

/// E2_RUN: `RunOnChange` roda na criação, quando o componente muda e quando um buffer ligado é
/// modificado na CPU — e só então.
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
    assert_eq!(gpu.read(&n)[0], 1, "deveria rodar só na criação");
    gpu.world_mut().get_mut::<Tick>(job).unwrap().v = UVec4::ONE;
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 2, "mudança do componente");
    gpu.assets(|g: &mut GpuAssets| g.write_range(&input, 0, &[7u32]));
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 3, "mudança do buffer ligado");
    gpu.update_n(20);
    assert_eq!(gpu.read(&n)[0], 3, "sem mudança não roda");
    println!("PASS RunOnChange: 3 execuções (criação, componente, buffer) em 80+ frames");
}

/// E2_RUN: `RunManual` só roda com `GpuCommands::trigger`, uma vez por disparo.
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
    println!("PASS RunManual: só roda com trigger (2 + 1 disparos → 3 execuções)");
}

/// Correção da leva 3 (prism_std): um `GpuAlgorithm` gravado antes de o shader carregar era
/// descartado (ou, com vários kernels, rodava só em parte). Agora o algoritmo inteiro é adiado
/// até ficar pronto e roda uma vez, atômico, na ordem de gravação.
#[prism_test]
fn gpu_algorithm_deferred_until_shader_ready(gpu: &mut GpuTestContext) {
    gpu.app().add_gpu_algorithm::<TwoTags>();
    let buf = gpu.buffer(vec![0u32; 8]);
    {
        let w = gpu.world_mut();
        let mut st = SystemState::<GpuCommands>::new(w);
        let mut cmds = st.get_mut(w).expect("GpuCommands");
        // Sem aquecimento: o shader `append.wesl` ainda não carregou.
        cmds.run(TwoTags { log: buf.clone() });
        cmds.dispatch(Append {
            log: buf.clone(),
            tag: UVec4::splat(3),
        })
        .threads(1);
        st.apply(w);
    }
    let frames = gpu.update_until("os comandos adiados", 600, |w| {
        w.resource::<GpuCommandQueue>().is_empty()
    });
    let log = gpu.read(&buf);
    assert_eq!(&log[..4], &[3, 1, 2, 3], "{log:?}");
    println!("PASS GpuAlgorithm adiado {frames} frames até o shader carregar: {log:?}");
}
