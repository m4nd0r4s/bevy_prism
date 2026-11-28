//! Scenarios from `gpu_kernels.rs` (Phase 1) rewritten with `#[prism_test]` (bead E2_TEST): what
//! there takes ~100 lines of `App`, state and checking system fits here in a few lines.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) each test prints `SKIP` and passes.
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

/// Scenario 2 of `gpu_kernels.rs`: `RunOnce` with `override WG` (default 16, kernel 64) covers the
/// whole buffer exactly once.
#[prism_test]
fn run_once_with_override_constant(gpu: &mut GpuTestContext) {
    let data = gpu.buffer(vec![0u32; 1000]);
    gpu.run(Fill { data: data.clone() }, Dispatch::per_element(&data));
    assert_eq!(gpu.read(&data), vec![1u32; 1000]);
    // Again: adds 1 more (`RunOnce` runs once per request).
    gpu.run(Fill { data: data.clone() }, Dispatch::per_element(&data));
    assert_eq!(gpu.read(&data), vec![2u32; 1000]);
}

/// Scenario 4: `#[variant]` (bool + `GpuType` enum) selects the pipeline.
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

/// Scenario 1: `Consume` reads, in the same stage, what `Produce` wrote, even when spawned first
/// (`JobOrder` decides). With `shuffle_seeds`, the system order varies on each run and the result
/// must be the same (with the `prism_test/shuffle` feature; without it, it runs once).
#[prism_test(shuffle_seeds = 4)]
fn produce_consume_order_is_schedule_independent(gpu: &mut GpuTestContext) {
    const N: u64 = 1000;
    // Warms up both pipelines, so the pair below runs in the same frame.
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
    // Both must run in the same frame: only then is `out` = [42; 2N].
    gpu.update_until("both jobs", 600, |w| {
        [consume, produce]
            .iter()
            .all(|&e| w.entity(e).contains::<Paused>())
    });
    assert_eq!(gpu.read(&out), vec![42u32; 2 * N as usize]);
}
