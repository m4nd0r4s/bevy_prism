//! R5 (prism-aov.28): limite de storage buffers por estágio. Com o limite do WebGPU (8) forçado
//! ([`set_storage_buffer_limit_override`]), um material com 9 `#[storage(read)]` é recusado no
//! `specialize` com a lista dos bindings (log + `storage_limit_reports`), e o pipeline falha no
//! `PipelineCache` do Bevy (não no wgpu). Um material com 1 `#[storage]` cabe, junto com os
//! storage buffers do próprio Bevy.
//!
//! Binário próprio: o limite forçado é global ao processo.
//!
//!   cargo test -p prism_material --test storage_limit

use std::panic::{AssertUnwindSafe, catch_unwind};

use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_gpu::capabilities::{
    WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE, set_storage_buffer_limit_override,
};
use prism_material::prelude::*;
use prism_material::specialize::storage_limit_reports;
use prism_test::{GpuTestContext, PreviewScene, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/storage_few.wesl")]
struct StorageFew {
    #[storage(read)]
    s0: GpuBuffer<f32>,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/storage_many.wesl")]
struct StorageMany {
    #[storage(read)]
    s0: GpuBuffer<f32>,
    #[storage(read)]
    s1: GpuBuffer<f32>,
    #[storage(read)]
    s2: GpuBuffer<f32>,
    #[storage(read)]
    s3: GpuBuffer<f32>,
    #[storage(read)]
    s4: GpuBuffer<f32>,
    #[storage(read)]
    s5: GpuBuffer<f32>,
    #[storage(read)]
    s6: GpuBuffer<f32>,
    #[storage(read)]
    s7: GpuBuffer<f32>,
    #[storage(read)]
    s8: GpuBuffer<f32>,
}

#[prism_test]
fn storage_buffer_limit_lists_the_bindings(gpu: &mut GpuTestContext) {
    set_storage_buffer_limit_override(Some(WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE));
    gpu.app()
        .add_surface_material::<StorageFew>()
        .add_surface_material::<StorageMany>();

    // Cabe: 1 do material + os do Bevy.
    let b = gpu.buffer(vec![0.0f32; 4]);
    gpu.render_material_preview(StorageFew { s0: b.clone() }, PreviewScene::Sphere);
    assert!(
        !storage_limit_reports()
            .iter()
            .any(|r| r.contains("storage_few")),
        "{:?}",
        storage_limit_reports()
    );

    // Não cabe: 9 do material.
    let m = StorageMany {
        s0: b.clone(),
        s1: b.clone(),
        s2: b.clone(),
        s3: b.clone(),
        s4: b.clone(),
        s5: b.clone(),
        s6: b.clone(),
        s7: b.clone(),
        s8: b,
    };
    let r = catch_unwind(AssertUnwindSafe(|| {
        gpu.render_material_preview(m, PreviewScene::Sphere);
    }));
    set_storage_buffer_limit_override(None);
    // O harness entra em pânico com a mensagem do pipeline em `Err` (o shader de erro do Prism,
    // não um erro de validação do wgpu nem um pânico do Bevy).
    let msg = r
        .expect_err("o pipeline acima do limite deveria falhar")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    assert!(
        msg.contains("prism_storage_buffer_limit_exceeded_see_log"),
        "pânico inesperado: {msg}"
    );
    let reports = storage_limit_reports();
    let report = reports
        .iter()
        .find(|r| r.contains("`storage_many` (main pass)") && r.contains("estágio fragment"))
        .unwrap_or_else(|| panic!("sem relatório do fragment: {reports:#?}"));
    println!("{report}");
    assert!(
        report.contains("acima do limite (8 por estágio)"),
        "{report}"
    );
    for i in 0..9 {
        assert!(
            report.contains(&format!("`s{i}` (material `storage_many`)")),
            "s{i}: {report}"
        );
    }
    // Os do Bevy entram na conta e na lista: no main pass deste preview (luzes clusterizadas +
    // `mesh[]`), 4 no fragment; sobram 4 para o material no limite do WebGPU.
    let bevy = report.matches("Bevy (").count();
    println!("storage buffers do Bevy no fragment deste pipeline: {bevy}");
    assert!(bevy >= 1, "{report}");
}
