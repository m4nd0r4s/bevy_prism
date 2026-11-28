//! Golden image harness (prism-aov.24) with `StandardMaterial` scenes: each render mode the
//! surface material tests use (forward, MSAA, prepass+SSAO, masked, deferred, OIT) has a file
//! golden, and a control proves the comparison sees the shadow.
//!
//! Golden images: `tests/golden/<adapter>/*.png`; `PRISM_UPDATE_GOLDEN=1` rewrites them.

use bevy::light::NotShadowCaster;
use bevy::post_process::effect_stack::Vignette;
use bevy::prelude::*;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
    row_materials,
};

/// The three reference spheres, optionally without casting shadows.
fn row(
    gpu: &mut GpuTestContext,
    scene: PreviewScene,
    settings: &PreviewSettings,
    alpha_mode: AlphaMode,
    alpha: f32,
    masked_texture: bool,
    shadows: bool,
) -> Rgba8Image {
    gpu.render_preview_with(scene, settings, |world, anchors| {
        let tex = masked_texture.then(|| anchors.checker.clone());
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(alpha_mode, alpha, tex))
        {
            let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
            let mut e = world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
            if !shadows {
                e.insert(NotShadowCaster);
            }
        }
    })
}

#[prism_test]
fn std_sphere_golden(gpu: &mut GpuTestContext) {
    let img = gpu.render_material_preview(
        StandardMaterial {
            base_color: Color::srgb(0.8, 0.3, 0.1),
            perceptual_roughness: 0.4,
            ..default()
        },
        PreviewScene::Sphere,
    );
    gpu.assert_golden("std_sphere", &img, Tolerance::GOLDEN_FILE);
}

#[prism_test]
fn std_row_forward_golden_and_shadow_control(gpu: &mut GpuTestContext) {
    let s = PreviewSettings::default();
    let a = row(
        gpu,
        PreviewScene::SpheresRow,
        &s,
        AlphaMode::Opaque,
        1.0,
        false,
        true,
    );
    gpu.assert_golden("std_row_forward", &a, Tolerance::GOLDEN_FILE);
    // Determinism within the same process: the same scene again is identical.
    let b = row(
        gpu,
        PreviewScene::SpheresRow,
        &s,
        AlphaMode::Opaque,
        1.0,
        false,
        true,
    );
    gpu.assert_images_match("std_row_forward_repeat", &a, &b, Tolerance::Exact);
    // Control: without the spheres' shadows the image MUST differ.
    let c = row(
        gpu,
        PreviewScene::SpheresRow,
        &s,
        AlphaMode::Opaque,
        1.0,
        false,
        false,
    );
    gpu.assert_images_differ("std_row_forward_no_shadow", &a, &c);
}

#[prism_test]
fn std_row_msaa_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings {
        msaa: Msaa::Sample4,
        ..default()
    };
    let a = row(
        gpu,
        PreviewScene::SpheresRow,
        &s,
        AlphaMode::Opaque,
        1.0,
        false,
        true,
    );
    gpu.assert_golden("std_row_msaa4", &a, Tolerance::GOLDEN_FILE);
}

#[prism_test]
fn std_masked_prepass_ssao_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..default()
    };
    let a = row(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        AlphaMode::Mask(0.5),
        1.0,
        true,
        true,
    );
    gpu.assert_golden("std_masked_ssao", &a, Tolerance::GOLDEN_FILE);
}

#[prism_test]
fn std_row_deferred_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings {
        deferred: true,
        ..default()
    };
    let a = row(
        gpu,
        PreviewScene::SpheresRow,
        &s,
        AlphaMode::Opaque,
        1.0,
        false,
        true,
    );
    gpu.assert_golden("std_row_deferred", &a, Tolerance::GOLDEN_FILE);
}

#[prism_test]
fn std_oit_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings {
        oit: true,
        ..default()
    };
    let a = row(
        gpu,
        PreviewScene::OitStack,
        &s,
        AlphaMode::Blend,
        0.55,
        false,
        true,
    );
    gpu.assert_golden("std_oit_blend", &a, Tolerance::GOLDEN_FILE);
}

/// Preview with post-processing (Phase 5 §6.1, prism-0cz.35): Bevy's `Vignette` on the preview
/// camera via [`PreviewSettings::post`]. Exact golden (rerun 0/255), identical repetition and a
/// control without the effect.
#[prism_test]
fn std_row_post_vignette_golden(gpu: &mut GpuTestContext) {
    let plain = PreviewSettings::default();
    let post = PreviewSettings::default().post(Vignette {
        intensity: 0.8,
        radius: 0.6,
        ..default()
    });
    let render = |gpu: &mut GpuTestContext, s: &PreviewSettings| {
        row(
            gpu,
            PreviewScene::SpheresRow,
            s,
            AlphaMode::Opaque,
            1.0,
            false,
            true,
        )
    };
    let a = render(gpu, &post);
    gpu.assert_golden("std_row_post_vignette", &a, Tolerance::Exact);
    let b = render(gpu, &post);
    gpu.assert_images_match("std_row_post_vignette_repeat", &a, &b, Tolerance::Exact);
    let c = render(gpu, &plain);
    gpu.assert_images_differ("std_row_post_vignette_control", &a, &c);
}

/// Depth + normal + motion vectors (what `bevy_prism::scene` reads). Exact golden; against
/// forward without prepass it only differs by the quantized normal the main pass rereads from the
/// prepass (`LOAD_PREPASS_NORMALS`): few pixels > 2.
#[prism_test]
fn std_row_prepass_motion_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_MOTION,
        ..default()
    };
    let a = row(
        gpu,
        PreviewScene::SpheresRow,
        &s,
        AlphaMode::Opaque,
        1.0,
        false,
        true,
    );
    gpu.assert_golden("std_row_prepass_motion", &a, Tolerance::Exact);
    let forward = row(
        gpu,
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        AlphaMode::Opaque,
        1.0,
        false,
        true,
    );
    gpu.assert_images_match(
        "std_row_prepass_motion_vs_forward",
        &forward,
        &a,
        Tolerance::Outliers {
            threshold: 2,
            max_fraction: 0.001,
        },
    );
}
