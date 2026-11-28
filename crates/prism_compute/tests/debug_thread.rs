//! Debug nos kernels (prism-sjr.9, prism-sjr.11; `docs/phase-4-design.md` §4.1, §4.4). Roda com
//! e sem a feature `debug`:
//!
//!   cargo test -p prism_compute --test debug_thread
//!   cargo test -p prism_compute --features debug --test debug_thread
//!
//! - `debug_watch_kernel`: um `ComputeJob` (reflection) escolhido no inspetor de thread grava os
//!   `debug::watch_*` da thread e o inspetor lê os elementos `input[i]`/`output[i]`.
//! - `kernel_debug_group_only_with_feature`: sem a feature (ou sem seleção), o pipeline do kernel
//!   não tem `@group(3)` nem os defs `PRISM_DEBUG`; com a feature e o job escolhido, tem.

use bevy::prelude::*;
use bevy::render::RenderApp;
use prism_compute::load_kernel_asset;
use prism_compute::prelude::*;
use prism_debug::{DebugReports, DebugSelection, DebugWatch, ThreadBinding, WatchValue};
use prism_test::{GpuTestContext, prism_test};

/// `(algum pipeline prism_kernel_main tem @group(3), algum tem o def PRISM_DEBUG)`.
fn kernel_debug(gpu: &mut GpuTestContext) -> (bool, bool) {
    let render = gpu.app().get_sub_app(RenderApp).unwrap().world();
    let (pipes, _) = prism_bevy_compat::pipelines::details(render, "prism_kernel_main");
    assert!(!pipes.is_empty(), "pipeline do kernel");
    let group3 = pipes.iter().any(|p| p.layout.len() > 3);
    let def = pipes.iter().any(|p| {
        p.stages.iter().any(|s| {
            s.defs
                .iter()
                .any(|d| format!("{d:?}").contains("\"PRISM_DEBUG\""))
        })
    });
    (group3, def)
}

fn spawn_job(gpu: &mut GpuTestContext) -> (Entity, Vec<f32>) {
    let kernel = load_kernel_asset(gpu.world_mut(), "shaders/dbg_affine.wesl#main");
    let input: Vec<f32> = (0..256).map(|i| i as f32 * 0.5).collect();
    let a = gpu.buffer(input.clone());
    let out = gpu.buffer(vec![0.0f32; 256]);
    let job = gpu.spawn((
        ComputeJob::new(kernel)
            .bind("input", &a)
            .bind("output", &out),
        Dispatch::per_element(&a),
        DebugWatch::labels(["v", "i"]).log(),
    ));
    gpu.update_until("o ComputeJob", 600, |w| {
        w.entity(job)
            .get::<JobStatus>()
            .is_some_and(|s| s.is_ready())
    });
    (job, input)
}

#[prism_test]
fn kernel_debug_group_only_with_feature(gpu: &mut GpuTestContext) {
    let (job, _) = spawn_job(gpu);
    gpu.update_n(3);
    assert_eq!(
        kernel_debug(gpu),
        (false, false),
        "sem seleção: sem grupo de debug"
    );
    gpu.world_mut().insert_resource(DebugSelection::Thread {
        job,
        gid: UVec3::new(3, 0, 0),
    });
    gpu.update_n(5);
    let (group3, def) = kernel_debug(gpu);
    println!(
        "feature debug = {}: @group(3) = {group3}, PRISM_DEBUG = {def}",
        prism_debug::ENABLED
    );
    assert_eq!((group3, def), (prism_debug::ENABLED, prism_debug::ENABLED));
}

#[prism_test]
fn debug_watch_kernel(gpu: &mut GpuTestContext) {
    if !prism_debug::ENABLED {
        println!("SKIP debug_watch_kernel: sem a feature `debug`");
        return;
    }
    let (job, input) = spawn_job(gpu);
    let gid = UVec3::new(37, 0, 0);
    gpu.world_mut()
        .insert_resource(DebugSelection::Thread { job, gid });
    gpu.update_until("o relatório da thread", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.thread.as_ref().is_some_and(|t| t.watch.len() == 2)
            && r.thread_bindings.len() == 2
            && r.thread_bindings.iter().all(|b| b.before.is_some())
    });
    let r = gpu.world().resource::<DebugReports>().clone();
    let t = r.thread.unwrap();
    println!("watch {:?}", t.watch);
    assert_eq!(t.hits, 1);
    assert_eq!(t.watch[0], (0, WatchValue::F32(input[37])));
    assert_eq!(t.watch[1], (1, WatchValue::U32(37)));
    let get = |name: &str| {
        r.thread_bindings
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .clone()
    };
    let (i, o) = (get("input"), get("output"));
    assert_eq!(i.index, 37);
    assert_eq!(
        ThreadBinding::read::<f32>(i.after.as_ref()),
        Some(input[37])
    );
    assert_eq!(
        ThreadBinding::read::<f32>(o.after.as_ref()),
        Some(input[37] * 2.0 + 1.0)
    );
    assert_eq!(i.element_type, "f32");
}
