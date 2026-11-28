//! `gpu_error_attribution` (prism-sjr.15, `docs/phase-4-design.md` §4.6): an invalid dispatch
//! (workgroups above `max_compute_workgroups_per_dimension`) produces a **real** wgpu validation
//! error; Prism's handler finds the owner (from the recorded dispatch's workgroups, because the
//! wgpu 30 message does not carry the label), puts the job in
//! quarantine (`Paused` + `Quarantined`), returns `Ignore` and the app keeps rendering (another
//! job keeps running).
//!
//!   cargo test -p prism_inspector_core --test gpu_error_attribution

use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_compute::{Quarantined, RunEvery};
use prism_gpu::{GpuBuffer, GpuErrorLog, GpuErrorQuarantine};
use prism_inspector_core::{ErrorSource, InspectorCorePlugin, InspectorModel, refresh_now};
use prism_test::GpuTestContext;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boom.wesl")]
struct BoomKernel {
    #[storage(read_write)]
    out: GpuBuffer<u32>,
}

#[test]
fn gpu_error_attribution() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app().add_plugins(InspectorCorePlugin);
    gpu.world_mut()
        .insert_resource(GpuErrorQuarantine { enabled: true });
    gpu.add_kernel::<BoomKernel>();
    let good_buf = gpu.buffer(vec![0u32; 256]);
    let bad_buf = gpu.buffer(vec![0u32; 256]);
    let good = gpu.spawn((
        BoomKernel {
            out: good_buf.clone(),
        },
        Dispatch::per_element(&good_buf),
        RunEvery::Frame,
    ));
    gpu.update_until("the good job runs", 120, |w| {
        w.get::<JobStatus>(good).is_some_and(JobStatus::is_ready)
    });
    // 2D above the limit: Prism does not fold `Dispatch::workgroups`, wgpu rejects it.
    let bad = gpu.spawn((
        BoomKernel { out: bad_buf },
        Dispatch::workgroups(UVec3::new(70_000, 2, 1)),
    ));
    gpu.update_until("the quarantine", 120, |w| {
        w.get::<Quarantined>(bad).is_some()
    });
    let log = gpu.world().resource::<GpuErrorLog>().clone();
    let rec = log.entries.last().expect("error recorded");
    println!("wgpu error: {:?}: {}", rec.ty, rec.description);
    // No label in the message (wgpu without the `debug` feature): the owner comes from the
    // workgroups of the dispatch Prism recorded (`prism_job_<node>`).
    let owner = rec.owner.clone().unwrap_or_default();
    assert!(owner.starts_with("prism_job_boom_kernel#"), "{owner}");
    assert!(rec.quarantined);
    assert!(gpu.world().get::<Paused>(bad).is_some());
    assert!(gpu.world().get::<JobStatus>(bad).unwrap().is_error());
    // The app keeps going: more frames, the good job stays ready, no new errors (the bad one is paused).
    let before = log.total;
    gpu.update_n(30);
    assert!(gpu.world().get::<JobStatus>(good).unwrap().is_ready());
    assert!(
        gpu.read(&good_buf)
            .iter()
            .enumerate()
            .all(|(i, v)| *v == i as u32)
    );
    assert_eq!(gpu.world().resource::<GpuErrorLog>().total, before);
    // The inspector model: a GPU error with an owner, and the job in quarantine.
    refresh_now(gpu.world_mut());
    let m = gpu.world().resource::<InspectorModel>().clone();
    let e = m
        .errors
        .iter()
        .find(|e| e.source == ErrorSource::Gpu)
        .expect("GPU ErrorEntry");
    assert!(e.owner.starts_with("job boom_kernel#"), "{}", e.owner);
    assert!(e.quarantined);
    let j = m.jobs.iter().find(|j| j.entity == bad).unwrap();
    assert!(j.quarantined && j.paused);
}
