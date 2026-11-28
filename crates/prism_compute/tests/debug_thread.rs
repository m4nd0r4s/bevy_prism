//! Kernel debugging (prism-sjr.9, prism-sjr.11; `docs/phase-4-design.md` §4.1, §4.4). Runs with
//! and without the `debug` feature:
//!
//!   cargo test -p prism_compute --test debug_thread
//!   cargo test -p prism_compute --features debug --test debug_thread
//!
//! - `debug_watch_kernel`: a `ComputeJob` (reflection) selected in the thread inspector records the
//!   thread's `debug::watch_*` and the inspector reads the elements `input[i]`/`output[i]`.
//! - `kernel_debug_group_only_with_feature`: without the feature (or without a selection), the
//!   kernel pipeline has neither `@group(3)` nor the `PRISM_DEBUG` defs; with the feature and the
//!   job selected, it has both.

use bevy::prelude::*;
use bevy::render::RenderApp;
use prism_compute::load_kernel_asset;
use prism_compute::prelude::*;
use prism_debug::{DebugReports, DebugSelection, DebugWatch, ThreadBinding, WatchValue};
use prism_test::{GpuTestContext, prism_test};

/// `(some prism_kernel_main pipeline has @group(3), some has the PRISM_DEBUG def)`.
fn kernel_debug(gpu: &mut GpuTestContext) -> (bool, bool) {
    let render = gpu.app().get_sub_app(RenderApp).unwrap().world();
    let (pipes, _) = prism_bevy_compat::pipelines::details(render, "prism_kernel_main");
    assert!(!pipes.is_empty(), "kernel pipeline");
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
    gpu.update_until("the ComputeJob", 600, |w| {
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
        "no selection: no debug group"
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
        println!("SKIP debug_watch_kernel: without the `debug` feature");
        return;
    }
    let (job, input) = spawn_job(gpu);
    let gid = UVec3::new(37, 0, 0);
    gpu.world_mut()
        .insert_resource(DebugSelection::Thread { job, gid });
    gpu.update_until("the thread report", 120, |w| {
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

/// prism-0cz.54: a binding whose buffer has no `COPY_SRC` is listed with the reason instead of
/// encoding a copy that fails validation (which quits the app); the other bindings still read.
#[prism_test]
fn debug_thread_binding_without_copy_src(gpu: &mut GpuTestContext) {
    if !prism_debug::ENABLED {
        println!("SKIP debug_thread_binding_without_copy_src: without the `debug` feature");
        return;
    }
    let kernel = load_kernel_asset(gpu.world_mut(), "shaders/dbg_affine.wesl#main");
    let a = gpu.buffer_desc(
        prism_gpu::GpuBufferDesc::from_data((0..256).map(|i| i as f32).collect::<Vec<f32>>())
            .usage(
                prism_bevy_compat::render::BufferUsages::STORAGE
                    | prism_bevy_compat::render::BufferUsages::COPY_DST,
            ),
    );
    let out = gpu.buffer(vec![0.0f32; 256]);
    let job = gpu.spawn((
        ComputeJob::new(kernel)
            .bind("input", &a)
            .bind("output", &out),
        Dispatch::per_element(&a),
    ));
    gpu.update_until("the ComputeJob", 600, |w| {
        w.entity(job)
            .get::<JobStatus>()
            .is_some_and(|s| s.is_ready())
    });
    gpu.world_mut().insert_resource(DebugSelection::Thread {
        job,
        gid: UVec3::new(5, 0, 0),
    });
    gpu.update_until("the thread bindings", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.thread_bindings.len() == 2
            && r.thread_bindings
                .iter()
                .any(|b| b.name == "output" && b.after.is_some())
    });
    gpu.update_n(20);
    assert!(gpu.app().should_exit().is_none(), "the app keeps running");
    assert!(
        gpu.logs_containing("Caught rendering error").is_empty(),
        "{:?}",
        gpu.logs()
    );
    let r = gpu.world().resource::<DebugReports>().clone();
    let input = r
        .thread_bindings
        .iter()
        .find(|b| b.name == "input")
        .unwrap();
    assert_eq!(input.error.as_deref(), Some("not readable (no COPY_SRC)"));
    assert!(input.before.is_none() && input.after.is_none());
}
