//! R5 (prism-aov.28, prism-aov.38): per-stage limits. With the WebGPU limit forced
//! ([`set_stage_limit_override`]):
//!
//! - a material with 9 `#[storage(read)]` is rejected in `specialize` with the list of bindings
//!   (log + `storage_limit_reports`), and the pipeline fails in Bevy's `PipelineCache` (not in
//!   wgpu); a material with 1 `#[storage]` fits, together with Bevy's own storage buffers;
//! - **storage textures** (4 on WebGPU): 5 `#[storage_texture]` are rejected;
//! - **uniform buffers**: Bevy's (view, lights, fog, ...) and the material's `params` count
//!   (limit forced below what the main pass uses);
//! - **OIT**: a camera with `OrderIndependentTransparencySettings` adds Bevy storage buffers in
//!   the fragment; a transparent material with 4 `#[storage]` fits without OIT and does not with it.
//!
//! Separate binary: the forced limit is process-global.
//!
//! - **debug** (Phase 4 §4.1): with the `debug` feature, the debug buffer counts toward the
//!   fragment and the message suggests turning the feature off.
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

    // Fits: 1 from the material + Bevy's.
    let b = gpu.buffer(vec![0.0f32; 4]);
    gpu.render_material_preview(StorageFew { s0: b.clone() }, PreviewScene::Sphere);
    // (the reports are process-wide: another test may have rejected `storage_few` for
    // uniform buffers)
    assert!(
        !storage_limit_reports()
            .iter()
            .any(|r| r.contains("`storage_few`") && r.contains("storage buffers")),
        "{:?}",
        storage_limit_reports()
    );

    // Does not fit: 9 from the material.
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
    // The harness panics with the message of the pipeline in `Err` (Prism's error shader, not a
    // wgpu validation error nor a Bevy panic).
    let msg = r
        .expect_err("the pipeline above the limit should fail")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    assert!(
        msg.contains("prism_storage_buffer_limit_exceeded_see_log"),
        "unexpected panic: {msg}"
    );
    let reports = storage_limit_reports();
    let report = reports
        .iter()
        .find(|r| r.contains("`storage_many` (main pass)") && r.contains("fragment stage"))
        .unwrap_or_else(|| panic!("no fragment report: {reports:#?}"));
    println!("{report}");
    assert!(report.contains("above the limit (8 per stage)"), "{report}");
    for i in 0..9 {
        assert!(
            report.contains(&format!("`s{i}` (material `storage_many`)")),
            "s{i}: {report}"
        );
    }
    // Bevy's count and are listed: in this preview's main pass (clustered lights + `mesh[]`),
    // 4 in the fragment; 4 remain for the material at the WebGPU limit.
    let bevy = report.matches("Bevy (").count();
    println!("Bevy storage buffers in this pipeline's fragment: {bevy}");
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

/// Renders and returns the panic message (the rejected pipeline), or `None` if it passed.
fn render_panics(f: impl FnOnce()) -> Option<String> {
    catch_unwind(AssertUnwindSafe(f)).err().map(|e| {
        e.downcast::<String>()
            .map(|s| *s)
            .unwrap_or_else(|_| "panic without a message".into())
    })
}

fn report_with(needle: &[&str]) -> String {
    let reports = storage_limit_reports();
    reports
        .iter()
        .find(|r| needle.iter().all(|n| r.contains(n)))
        .cloned()
        .unwrap_or_else(|| panic!("no report with {needle:?}: {reports:#?}"))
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
    let msg = msg.expect("5 storage textures should exceed the WebGPU limit (4)");
    assert!(
        msg.contains("prism_storage_buffer_limit_exceeded_see_log"),
        "unexpected panic: {msg}"
    );
    let report = report_with(&[
        "`storage_tex_many` (main pass)",
        "storage textures in the fragment stage",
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
    // With the device limit, it fits. (Before forcing: the rejected pipeline stays in this
    // `App`'s Bevy specialization cache.)
    gpu.render_material_preview(StorageFew { s0: b.clone() }, PreviewScene::Sphere);
    // Limit forced to 2: the main pass uses more (view, lights, ... and the material's `params`).
    set_stage_limit_override(StageResource::UniformBuffers, Some(2));
    let msg = render_panics(|| {
        // MSAA 4x: another pipeline key (the MSAA-off one is already cached as a valid one).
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
        "the uniform limit (2) should reject the pipeline"
    );
    let report = report_with(&[
        "`storage_few` (main pass)",
        "uniform buffers in the fragment stage",
    ]);
    println!("{report}");
    assert!(
        report.contains("`params` (material `storage_few`)"),
        "{report}"
    );
    let bevy = report.matches("Bevy (").count();
    println!("Bevy uniform buffers in the main pass fragment: {bevy}");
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
    // Without OIT: 4 from the material + Bevy's fit in 8.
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
    // With OIT on the camera: the OIT buffers enter the fragment and exceed 8.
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
        // With the `debug` feature, the debug buffer (`@binding(127)`, fragment only) also
        // counts: the material's 4 + Bevy's + the debug one already exceed 8 without OIT, and
        // the message says how to get out (Phase 4 §4.1).
        assert!(
            plain.is_some(),
            "with the debug feature, it already exceeds the limit without OIT"
        );
        let report = report_with(&[
            "`storage_oit` (main pass)",
            "storage buffers in the fragment stage",
        ]);
        println!("{report}");
        assert!(
            report.contains("@binding(127): `debug (feature `debug`)`"),
            "{report}"
        );
        assert!(report.contains("turn off the `debug` feature"), "{report}");
    } else {
        assert!(plain.is_none(), "without OIT it should fit: {plain:?}");
    }
    assert!(oit.is_some(), "with OIT it should exceed the limit");
    // The OIT report is the one with the most Bevy buffers (with `debug` there is also the
    // no-OIT one).
    let report = storage_limit_reports()
        .into_iter()
        .filter(|r| r.contains("`storage_oit` (main pass)") && r.contains("fragment stage"))
        .max_by_key(|r| r.matches("Bevy (").count())
        .expect("storage_oit report");
    println!("{report}");
    let bevy = report.matches("Bevy (").count();
    println!("Bevy storage buffers in the fragment with OIT: {bevy}");
    assert!(bevy >= 5, "{report}");
}
