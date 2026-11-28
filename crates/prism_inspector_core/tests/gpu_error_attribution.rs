//! `gpu_error_attribution` (prism-sjr.15, `docs/phase-4-design.md` §4.6): um dispatch inválido
//! (workgroups acima de `max_compute_workgroups_per_dimension`) gera um erro de validação **real**
//! do wgpu; o handler do Prism acha o dono (pelos workgroups do dispatch gravado, porque a
//! mensagem do wgpu 30 não traz o label), põe o job em
//! quarentena (`Paused` + `Quarantined`), devolve `Ignore` e o app continua renderizando (um outro
//! job segue rodando).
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
        println!("SKIP: sem adapter de GPU");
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
    gpu.update_until("o job bom roda", 120, |w| {
        w.get::<JobStatus>(good).is_some_and(JobStatus::is_ready)
    });
    // 2D acima do limite: o Prism não dobra `Dispatch::workgroups`, o wgpu recusa.
    let bad = gpu.spawn((
        BoomKernel { out: bad_buf },
        Dispatch::workgroups(UVec3::new(70_000, 2, 1)),
    ));
    gpu.update_until("a quarentena", 120, |w| w.get::<Quarantined>(bad).is_some());
    let log = gpu.world().resource::<GpuErrorLog>().clone();
    let rec = log.entries.last().expect("erro registrado");
    println!("erro do wgpu: {:?}: {}", rec.ty, rec.description);
    // Sem label na mensagem (wgpu sem a feature `debug`): o dono sai dos workgroups do dispatch
    // que o Prism gravou (`prism_job_<nó>`).
    let owner = rec.owner.clone().unwrap_or_default();
    assert!(owner.starts_with("prism_job_boom_kernel#"), "{owner}");
    assert!(rec.quarantined);
    assert!(gpu.world().get::<Paused>(bad).is_some());
    assert!(gpu.world().get::<JobStatus>(bad).unwrap().is_error());
    // O app continua: mais frames, o job bom segue pronto, sem novos erros (o ruim está pausado).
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
    // O modelo do inspector: um erro de GPU com dono, e o job em quarentena.
    refresh_now(gpu.world_mut());
    let m = gpu.world().resource::<InspectorModel>().clone();
    let e = m
        .errors
        .iter()
        .find(|e| e.source == ErrorSource::Gpu)
        .expect("ErrorEntry de GPU");
    assert!(e.owner.starts_with("job boom_kernel#"), "{}", e.owner);
    assert!(e.quarantined);
    let j = m.jobs.iter().find(|j| j.entity == bad).unwrap();
    assert!(j.quarantined && j.paused);
}
