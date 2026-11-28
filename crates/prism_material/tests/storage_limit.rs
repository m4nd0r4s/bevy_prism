//! R5 (prism-aov.28, prism-aov.38): limites por estágio. Com o limite do WebGPU forçado
//! ([`set_stage_limit_override`]):
//!
//! - um material com 9 `#[storage(read)]` é recusado no `specialize` com a lista dos bindings
//!   (log + `storage_limit_reports`), e o pipeline falha no `PipelineCache` do Bevy (não no
//!   wgpu); um material com 1 `#[storage]` cabe, junto com os storage buffers do próprio Bevy;
//! - **storage textures** (4 no WebGPU): 5 `#[storage_texture]` são recusadas;
//! - **uniform buffers**: os do Bevy (view, luzes, fog, ...) e o `params` do material entram
//!   na conta (limite forçado abaixo do que o main pass usa);
//! - **OIT**: a câmera com `OrderIndependentTransparencySettings` acrescenta storage buffers do
//!   Bevy no fragment; um material transparente com 4 `#[storage]` cabe sem OIT e não cabe com.
//!
//! Binário próprio: o limite forçado é global ao processo.
//!
//! - **debug** (Fase 4 §4.1): com a feature `debug`, o buffer de debug entra na conta do fragment
//!   e a mensagem sugere desligar a feature.
//!
//!   cargo test -p prism_material --test storage_limit
//!   cargo test -p prism_material --features debug --test storage_limit

use std::panic::{AssertUnwindSafe, catch_unwind};

use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_gpu::GpuTexture;
use prism_gpu::capabilities::{
    StageResource, WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE, WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE,
    set_stage_limit_override, set_storage_buffer_limit_override,
};
use prism_material::prelude::*;
use prism_material::specialize::storage_limit_reports;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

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
    // (os relatórios são do processo: outro teste pode ter recusado o `storage_few` por
    // uniform buffers)
    assert!(
        !storage_limit_reports()
            .iter()
            .any(|r| r.contains("`storage_few`") && r.contains("storage buffers")),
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

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/storage_tex_many.wesl")]
struct StorageTexMany {
    #[storage_texture(read, format = "rgba8unorm")]
    t0: GpuTexture,
    #[storage_texture(read, format = "rgba8unorm")]
    t1: GpuTexture,
    #[storage_texture(read, format = "rgba8unorm")]
    t2: GpuTexture,
    #[storage_texture(read, format = "rgba8unorm")]
    t3: GpuTexture,
    #[storage_texture(read, format = "rgba8unorm")]
    t4: GpuTexture,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/storage_oit.wesl", blend = AlphaBlend)]
struct StorageOit {
    #[storage(read)]
    s0: GpuBuffer<f32>,
    #[storage(read)]
    s1: GpuBuffer<f32>,
    #[storage(read)]
    s2: GpuBuffer<f32>,
    #[storage(read)]
    s3: GpuBuffer<f32>,
}

/// Renderiza e devolve a mensagem do pânico (o pipeline recusado), ou `None` se passou.
fn render_panics(f: impl FnOnce()) -> Option<String> {
    catch_unwind(AssertUnwindSafe(f)).err().map(|e| {
        e.downcast::<String>()
            .map(|s| *s)
            .unwrap_or_else(|_| "pânico sem mensagem".into())
    })
}

fn report_with(needle: &[&str]) -> String {
    let reports = storage_limit_reports();
    reports
        .iter()
        .find(|r| needle.iter().all(|n| r.contains(n)))
        .cloned()
        .unwrap_or_else(|| panic!("sem relatório com {needle:?}: {reports:#?}"))
}

#[prism_test]
fn storage_texture_limit_lists_the_bindings(gpu: &mut GpuTestContext) {
    set_stage_limit_override(
        StageResource::StorageTextures,
        Some(WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE),
    );
    gpu.app().add_surface_material::<StorageTexMany>();
    let tex = gpu.assets(|a| {
        a.storage_texture_2d(
            UVec2::new(4, 4),
            prism_bevy_compat::render::TextureFormat::Rgba8Unorm,
        )
    });
    let m = StorageTexMany {
        t0: tex.clone(),
        t1: tex.clone(),
        t2: tex.clone(),
        t3: tex.clone(),
        t4: tex,
    };
    let msg = render_panics(|| {
        gpu.render_material_preview(m, PreviewScene::Sphere);
    });
    set_stage_limit_override(StageResource::StorageTextures, None);
    let msg = msg.expect("5 storage textures deveriam passar do limite do WebGPU (4)");
    assert!(
        msg.contains("prism_storage_buffer_limit_exceeded_see_log"),
        "pânico inesperado: {msg}"
    );
    let report = report_with(&[
        "`storage_tex_many` (main pass)",
        "storage textures no estágio fragment",
    ]);
    println!("{report}");
    assert!(report.contains("5 storage textures"), "{report}");
    for i in 0..5 {
        assert!(
            report.contains(&format!("`t{i}` (material `storage_tex_many`)")),
            "{report}"
        );
    }
}

#[prism_test]
fn uniform_buffer_limit_counts_bevy_and_material(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<StorageFew>();
    let b = gpu.buffer(vec![0.0f32; 4]);
    // Com o limite do device, cabe. (Antes de forçar: o pipeline recusado fica no cache de
    // especialização do Bevy deste `App`.)
    gpu.render_material_preview(StorageFew { s0: b.clone() }, PreviewScene::Sphere);
    // Limite forçado em 2: o main pass usa mais (view, luzes, ... e o `params` do material).
    set_stage_limit_override(StageResource::UniformBuffers, Some(2));
    let msg = render_panics(|| {
        // MSAA 4x: outra chave de pipeline (a do MSAA desligado já está no cache, boa).
        let s = PreviewSettings {
            msaa: Msaa::Sample4,
            ..Default::default()
        };
        let m = StorageFew { s0: b.clone() };
        gpu.render_preview_with(PreviewScene::Sphere, &s, |world, a| {
            let h = world.resource_mut::<Assets<StorageFew>>().add(m);
            world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
        });
    });
    set_stage_limit_override(StageResource::UniformBuffers, None);
    assert!(
        msg.is_some(),
        "o limite de uniforms (2) deveria recusar o pipeline"
    );
    let report = report_with(&[
        "`storage_few` (main pass)",
        "uniform buffers no estágio fragment",
    ]);
    println!("{report}");
    assert!(
        report.contains("`params` (material `storage_few`)"),
        "{report}"
    );
    let bevy = report.matches("Bevy (").count();
    println!("uniform buffers do Bevy no fragment do main pass: {bevy}");
    assert!(bevy >= 2, "{report}");
}

#[prism_test]
fn oit_adds_bevy_storage_buffers_to_the_count(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<StorageOit>();
    let b = gpu.buffer(vec![0.5f32; 4]);
    let mat = || StorageOit {
        s0: b.clone(),
        s1: b.clone(),
        s2: b.clone(),
        s3: b.clone(),
    };
    set_storage_buffer_limit_override(Some(WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE));
    // Sem OIT: 4 do material + os do Bevy cabem em 8.
    let plain = render_panics(|| {
        let m = mat();
        gpu.render_preview_with(
            PreviewScene::Sphere,
            &PreviewSettings::default(),
            |world, a| {
                let h = world.resource_mut::<Assets<StorageOit>>().add(m);
                world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
            },
        );
    });
    // Com OIT na câmera: os buffers do OIT entram no fragment e passam de 8.
    let oit = render_panics(|| {
        let m = mat();
        let s = PreviewSettings {
            oit: true,
            ..Default::default()
        };
        gpu.render_preview_with(PreviewScene::Sphere, &s, |world, a| {
            let h = world.resource_mut::<Assets<StorageOit>>().add(m);
            world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
        });
    });
    set_storage_buffer_limit_override(None);
    if prism_debug::ENABLED {
        // Com a feature `debug`, o buffer de debug (`@binding(127)`, só fragment) também conta:
        // os 4 do material + os do Bevy + o de debug já passam de 8 sem OIT, e a mensagem diz
        // como sair (Fase 4 §4.1).
        assert!(
            plain.is_some(),
            "com a feature debug, sem OIT já passa do limite"
        );
        let report = report_with(&[
            "`storage_oit` (main pass)",
            "storage buffers no estágio fragment",
        ]);
        println!("{report}");
        assert!(
            report.contains("@binding(127): `debug (feature `debug`)`"),
            "{report}"
        );
        assert!(report.contains("desligue a feature `debug`"), "{report}");
    } else {
        assert!(plain.is_none(), "sem OIT deveria caber: {plain:?}");
    }
    assert!(oit.is_some(), "com OIT deveria passar do limite");
    // O relatório com OIT é o de mais buffers do Bevy (com `debug` há também o sem OIT).
    let report = storage_limit_reports()
        .into_iter()
        .filter(|r| r.contains("`storage_oit` (main pass)") && r.contains("estágio fragment"))
        .max_by_key(|r| r.matches("Bevy (").count())
        .expect("relatório do storage_oit");
    println!("{report}");
    let bevy = report.matches("Bevy (").count();
    println!("storage buffers do Bevy no fragment com OIT: {bevy}");
    assert!(bevy >= 5, "{report}");
}
