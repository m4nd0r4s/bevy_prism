//! Cenários do `gpu_kernels.rs` (Fase 1) reescritos com `#[prism_test]` (bead E2_TEST): o mesmo
//! que lá exige ~100 linhas de `App`, estado e sistema de verificação cabe em poucas linhas.
//!
//! Sem adapter de GPU (ou com `PRISM_SKIP_GPU=1`) cada teste imprime `SKIP` e passa.
//!
//!   cargo test -p prism_compute --test prism_test_kernels

use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::{GpuBuffer, GpuEnum, GpuType, GpuTypeAppExt};
use prism_test::{GpuTestContext, prism_test};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fill.wesl", entry = "main", constants(WG = 64))]
struct Fill {
    #[storage(read_write)]
    data: GpuBuffer<u32>,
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

/// Cenário 2 do `gpu_kernels.rs`: `RunOnce` com `override WG` (padrão 16, kernel 64) cobre o
/// buffer inteiro exatamente uma vez.
#[prism_test]
fn run_once_with_override_constant(gpu: &mut GpuTestContext) {
    let data = gpu.buffer(vec![0u32; 1000]);
    gpu.run(Fill { data: data.clone() }, Dispatch::per_element(&data));
    assert_eq!(gpu.read(&data), vec![1u32; 1000]);
    // De novo: soma mais 1 (o `RunOnce` roda uma vez por pedido).
    gpu.run(Fill { data: data.clone() }, Dispatch::per_element(&data));
    assert_eq!(gpu.read(&data), vec![2u32; 1000]);
}

/// Cenário 4: `#[variant]` (bool + enum `GpuType`) escolhe o pipeline.
#[prism_test]
fn variants_select_pipeline(gpu: &mut GpuTestContext) {
    gpu.app().register_gpu_enum::<Mode>();
    let out = gpu.buffer(vec![0u32; 3]);
    let k = |double, mode| VariantK {
        out: out.clone(),
        double,
        mode,
    };
    gpu.run(k(false, Mode::A), Dispatch::threads(1));
    assert_eq!(gpu.read(&out), [100, 0, Mode::B.to_gpu()]);
    gpu.run(k(true, Mode::B), Dispatch::threads(1));
    assert_eq!(gpu.read(&out), [205, 7, 5]);
}

/// Cenário 1: `Consume` lê, no mesmo estágio, o que `Produce` escreveu, mesmo spawnado antes
/// (o `JobOrder` manda). Com `shuffle_seeds`, a ordem dos sistemas varia a cada execução e o
/// resultado tem de ser o mesmo (com a feature `prism_test/shuffle`; sem ela roda uma vez).
#[prism_test(shuffle_seeds = 4)]
fn produce_consume_order_is_schedule_independent(gpu: &mut GpuTestContext) {
    const N: u64 = 1000;
    // Aquece os dois pipelines, para o par abaixo rodar no mesmo frame.
    let (wa, wo) = (gpu.buffer_uninit::<u32>(1), gpu.buffer_uninit::<u32>(2));
    gpu.run(
        Produce {
            a: wa.clone(),
            tick: UVec4::ZERO,
        },
        Dispatch::threads(1),
    );
    gpu.run(
        Consume {
            a: wa,
            out: wo,
            tick: UVec4::ZERO,
        },
        Dispatch::threads(1),
    );
    let a = gpu.buffer_uninit::<u32>(N);
    let out = gpu.buffer_uninit::<u32>(2 * N);
    let tick = UVec4::new(42, 0, 0, 0);
    let consume = gpu.spawn((
        Consume {
            a: a.clone(),
            out: out.clone(),
            tick,
        },
        Dispatch::per_element(&a),
        JobOrder(1),
        RunOnce,
        PipelinePolicy::BlockOnFirstUse,
    ));
    let produce = gpu.spawn((
        Produce { a: a.clone(), tick },
        Dispatch::per_element(&a),
        JobOrder(-1),
        RunOnce,
        PipelinePolicy::BlockOnFirstUse,
    ));
    // Os dois têm de rodar no mesmo frame: só então `out` = [42; 2N].
    gpu.update_until("os dois jobs", 600, |w| {
        [consume, produce]
            .iter()
            .all(|&e| w.entity(e).contains::<Paused>())
    });
    assert_eq!(gpu.read(&out), vec![42u32; 2 * N as usize]);
}
