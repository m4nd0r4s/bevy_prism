//! `GpuInstances` + surface material (prism-aov.21, prism-aov.22): Prism's own instanced path
//! in the main pass, the prepass, the G-buffer and shadows.
//!
//! - **Differential:** N instances of a `GpuInstances` with `InstancedMaterial` = the same N
//!   spheres as N regular entities with the **same** material asset (each with `MeshTag(i)`;
//!   the user module indexes by `instance_index + tag`), **casting shadows** (directional light
//!   with cascades and a point light) on the floor and the wall. Control: `NotShadowCaster` on
//!   the instanced entity removes the shadows and the image differs.
//! - **Prepass/SSAO and deferred:** the same differential with depth + normal prepass + SSAO and
//!   with `DeferredPrepass` (G-buffer).
//! - **Count on the GPU:** a kernel writes `instance_count = 3` into a buffer of 5; the image is
//!   that of the first 3 entities (with shadows: the count copy runs before the shadows), and
//!   differs from that of all 5.
//! - **Per view (prism-aov.26/.41):** `GpuInstances::per_view` + a `#[view(info)]` kernel that
//!   writes the list of each view's slot. With `RunInShadowViews` = 5 entities with shadows;
//!   without it, the shadows disappear (only the camera has a list).
//! - **Render layers (prism-3xc.27):** an instanced entity on a layer the camera does not render
//!   (and the lights, whose shadow views carry the light's layers) is not drawn, in the built-in
//!   material's path and in the surface material's. Before the fix every view drew every
//!   instanced entity, so a presentation camera on its own layer drew the whole scene again.
//!
//!   cargo test -p prism_instances --test surface_instances

use bevy::camera::visibility::RenderLayers;
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/instanced.wesl")]
struct InstancedMat {
    #[param]
    roughness: f32,
    /// Offset of each instance (`xyz`); also the `GpuInstances` buffer.
    #[storage(read)]
    placements: GpuBuffer<Vec4>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
}

/// Copies the instances into the list of each view's slot (`GpuInstances::per_view`).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fill_slots.wesl")]
struct FillSlots {
    #[storage(read)]
    src_p: GpuBuffer<Vec4>,
    #[storage(read)]
    src_c: GpuBuffer<Vec4>,
    #[storage(read_write)]
    dst_p: GpuBuffer<Vec4>,
    #[storage(read_write)]
    dst_c: GpuBuffer<Vec4>,
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[view(info)]
    info: ViewBinding,
}

/// Instances per slot (`fill_slots.wesl`).
const CAP: usize = 8;
/// Reserved slots (1 camera + 4 cascades + 6 point light faces, plus headroom).
const SLOTS: usize = 16;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/set_count.wesl")]
struct SetCount {
    #[storage(write)]
    args: GpuBuffer<u32>,
    #[uniform]
    count: UVec4,
}

const PLACEMENTS: [Vec4; 5] = [
    Vec4::new(-1.5, 0.6, 0.0, 0.0),
    Vec4::new(0.0, 0.6, 0.6, 0.0),
    Vec4::new(1.5, 0.6, 0.0, 0.0),
    Vec4::new(-0.8, 1.7, -0.7, 0.0),
    Vec4::new(0.8, 1.7, -0.7, 0.0),
];

const COLORS: [Vec4; 5] = [
    Vec4::new(0.85, 0.2, 0.15, 1.0),
    Vec4::new(0.15, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.35, 0.9, 1.0),
    Vec4::new(0.9, 0.8, 0.2, 1.0),
    Vec4::new(0.7, 0.3, 0.8, 1.0),
];

/// How to draw the spheres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Draw {
    /// `n` regular entities (`MeshMaterial3d` + `MeshTag(i)`), with or without `NotShadowCaster`.
    Entities { n: usize, casters: bool },
    /// One `GpuInstances::count(&placements, 5)`.
    Fixed,
    /// `GpuInstances::indirect`, with the `instance_count` written by a kernel.
    Indirect(u32),
    /// Like `Fixed`, with `NotShadowCaster` on the instanced entity.
    FixedNoShadow,
    /// `GpuInstances::per_view` + `FillSlots` (with or without `RunInShadowViews`).
    PerView { shadow_views: bool },
    /// Nothing (the empty scene).
    Nothing,
    /// Like `Fixed`, on `RenderLayers` layer 1 (the camera and the lights render layer 0).
    FixedOnLayer1,
    /// `GpuInstances` with the built-in material (no `InstancedMaterial`), unlit, on layer 0 or 1.
    Builtin { layer1: bool },
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedMat>();
    gpu.add_kernel::<SetCount>();
    gpu.add_kernel::<FillSlots>();
}

fn render(gpu: &mut GpuTestContext, draw: Draw) -> Rgba8Image {
    render_with(gpu, draw, &PreviewSettings::default())
}

fn render_with(gpu: &mut GpuTestContext, draw: Draw, settings: &PreviewSettings) -> Rgba8Image {
    let placements = gpu.buffer(PLACEMENTS.to_vec());
    let colors = gpu.buffer(COLORS.to_vec());
    let args = gpu.buffer(vec![0u32; 5]);
    // The built-in material's instances (`Draw::Builtin`).
    let transforms = gpu.buffer(
        PLACEMENTS
            .iter()
            .zip(COLORS)
            .map(|(p, c)| InstanceTransform::new(p.truncate(), 1.0, LinearRgba::from_vec4(c)))
            .collect::<Vec<_>>(),
    );
    let per_view = matches!(draw, Draw::PerView { .. }).then(|| {
        (
            gpu.buffer(vec![Vec4::ZERO; SLOTS * CAP]),
            gpu.buffer(vec![Vec4::ZERO; SLOTS * CAP]),
            gpu.buffer(vec![0u32; SLOTS]),
        )
    });
    gpu.render_preview_with(PreviewScene::Floor, settings, |world, anchors| {
        let (mat_p, mat_c) = match &per_view {
            Some((p, c, _)) => (p.clone(), c.clone()),
            None => (placements.clone(), colors.clone()),
        };
        let mat = world
            .resource_mut::<Assets<InstancedMat>>()
            .add(InstancedMat {
                roughness: 0.45,
                placements: mat_p,
                colors: mat_c,
            });
        let sphere = Mesh3d(anchors.sphere.clone());
        match draw {
            Draw::Entities { n, casters } => {
                for i in 0..n {
                    let mut e = world.spawn((
                        sphere.clone(),
                        MeshMaterial3d(mat.clone()),
                        MeshTag::new(i as u32),
                        Transform::IDENTITY,
                    ));
                    if !casters {
                        e.insert(NotShadowCaster);
                    }
                }
            }
            Draw::Fixed | Draw::FixedNoShadow => {
                let mut e = world.spawn((
                    sphere,
                    GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                ));
                if draw == Draw::FixedNoShadow {
                    e.insert(NotShadowCaster);
                }
            }
            Draw::PerView { shadow_views } => {
                let (dst_p, dst_c, counts) = per_view.clone().unwrap();
                let mut job = world.spawn((
                    FillSlots {
                        src_p: placements.clone(),
                        src_c: colors.clone(),
                        dst_p: dst_p.clone(),
                        dst_c,
                        counts: counts.clone(),
                        info: ViewBinding,
                    },
                    Dispatch::per_element(&placements),
                ));
                if shadow_views {
                    job.insert(RunInShadowViews);
                }
                world.spawn((
                    sphere,
                    GpuInstances::per_view(&dst_p, &counts, CAP as u32),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                ));
            }
            Draw::Nothing => {}
            Draw::FixedOnLayer1 => {
                world.spawn((
                    sphere,
                    GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                    InstancedMaterial::new(mat),
                    RenderLayers::layer(1),
                    Transform::IDENTITY,
                ));
            }
            Draw::Builtin { layer1 } => {
                let mut e = world.spawn((
                    sphere,
                    GpuInstances::count(&transforms, PLACEMENTS.len() as u32),
                    GpuInstanceMaterial::unlit(),
                    Transform::IDENTITY,
                ));
                if layer1 {
                    e.insert(RenderLayers::layer(1));
                }
            }
            Draw::Indirect(count) => {
                world.spawn((
                    SetCount {
                        args: args.clone(),
                        count: UVec4::new(count, 0, 0, 0),
                    },
                    Dispatch::per_element(&args),
                ));
                world.spawn((
                    sphere,
                    GpuInstances::indirect(&placements, &args),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                ));
            }
        }
    })
}

#[prism_test]
fn instanced_matches_separate_entities(gpu: &mut GpuTestContext) {
    setup(gpu);
    let reference = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
        },
    );
    let instanced = render(gpu, Draw::Fixed);
    let d = gpu.assert_images_match(
        "instanced_vs_entities_shadows",
        &reference,
        &instanced,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "GpuInstances + material vs 5 entities (with shadows): max {} / 255, mean {:.4}",
        d.max, d.mean
    );
    gpu.assert_golden("instanced_surface", &instanced, Tolerance::GOLDEN_FILE);
    // Control: without shadows cast by the instances the image changes.
    let no_shadow = render(gpu, Draw::FixedNoShadow);
    let c = gpu.assert_images_differ("instanced_shadow_control", &reference, &no_shadow);
    println!(
        "control (instances with NotShadowCaster): {:.2} % > 8",
        100.0 * c.fraction_over(8)
    );
    // Without shadows on both sides, equal (the v0.3 main pass is unchanged).
    let reference_ns = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: false,
        },
    );
    gpu.assert_images_match(
        "instanced_vs_entities_no_shadows",
        &reference_ns,
        &no_shadow,
        Tolerance::PRISM_VS_STANDARD,
    );
}

#[prism_test]
fn instanced_prepass_ssao_and_deferred_match_entities(gpu: &mut GpuTestContext) {
    setup(gpu);
    let ssao = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..Default::default()
    };
    let deferred = PreviewSettings {
        deferred: true,
        ..Default::default()
    };
    for (name, settings) in [("ssao", &ssao), ("deferred", &deferred)] {
        let reference = render_with(
            gpu,
            Draw::Entities {
                n: 5,
                casters: true,
            },
            settings,
        );
        let instanced = render_with(gpu, Draw::Fixed, settings);
        let d = gpu.assert_images_match(
            &format!("instanced_vs_entities_{name}"),
            &reference,
            &instanced,
            Tolerance::PRISM_VS_STANDARD,
        );
        println!(
            "{name}: GpuInstances vs 5 entities: max {} / 255, mean {:.4}",
            d.max, d.mean
        );
        gpu.assert_golden(
            &format!("instanced_surface_{name}"),
            &instanced,
            Tolerance::GOLDEN_FILE,
        );
    }
    // Control: SSAO has an effect in this scene (subtle: > 1 % of the pixels above 2/255). If the
    // instances were not in the depth/normal prepass, SSAO and the main pass's
    // `LOAD_PREPASS_NORMALS` would read the floor behind them and the differential above would
    // not give 0.
    let plain = render_with(gpu, Draw::Fixed, &PreviewSettings::default());
    let with_ssao = render_with(gpu, Draw::Fixed, &ssao);
    let c = ImageDiff::compute(&plain, &with_ssao);
    println!(
        "control (without prepass/SSAO): {:.2} % > 2, max {} / 255",
        100.0 * c.fraction_over(2),
        c.max
    );
    assert!(c.fraction_over(2) > 0.01, "SSAO did not change the image");
}

#[prism_test]
fn per_view_lists_feed_cameras_and_shadow_views(gpu: &mut GpuTestContext) {
    setup(gpu);
    let reference = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
        },
    );
    let per_view = render(gpu, Draw::PerView { shadow_views: true });
    let d = gpu.assert_images_match(
        "per_view_vs_entities",
        &reference,
        &per_view,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "GpuInstances::per_view + RunInShadowViews vs 5 entities: max {} / 255",
        d.max
    );
    // Without `RunInShadowViews`, only the camera has a list: the image is that of the instances
    // without shadows.
    let camera_only = render(
        gpu,
        Draw::PerView {
            shadow_views: false,
        },
    );
    let no_shadow = render(gpu, Draw::FixedNoShadow);
    gpu.assert_images_match(
        "per_view_camera_only",
        &no_shadow,
        &camera_only,
        Tolerance::PRISM_VS_STANDARD,
    );
    let c = gpu.assert_images_differ("per_view_shadow_control", &reference, &camera_only);
    println!(
        "control (job on the camera only): {:.2} % > 8",
        100.0 * c.fraction_over(8)
    );
}

#[prism_test]
fn gpu_written_count_is_respected(gpu: &mut GpuTestContext) {
    setup(gpu);
    let three = render(
        gpu,
        Draw::Entities {
            n: 3,
            casters: true,
        },
    );
    let five = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
        },
    );
    let indirect = render(gpu, Draw::Indirect(3));
    let d = gpu.assert_images_match(
        "instanced_indirect_3",
        &three,
        &indirect,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "instance_count = 3 written on the GPU vs 3 entities: max {} / 255",
        d.max
    );
    gpu.assert_images_differ("instanced_indirect_not_5", &five, &indirect);
    let all = render(gpu, Draw::Indirect(5));
    gpu.assert_images_match(
        "instanced_indirect_5",
        &five,
        &all,
        Tolerance::PRISM_VS_STANDARD,
    );
}

/// prism-3xc.27: a `GpuInstances` entity with a surface material honours `RenderLayers` like any
/// mesh (the offscreen presentation camera of the examples renders layer 31 only and must not
/// draw the scene again): main pass, prepass and shadow views.
#[prism_test]
fn surface_instances_respect_render_layers(gpu: &mut GpuTestContext) {
    setup(gpu);
    let empty = render(gpu, Draw::Nothing);
    // Control: on the camera's layer it draws something.
    let surface = render(gpu, Draw::Fixed);
    gpu.assert_images_differ("layers_control_surface", &empty, &surface);
    // On layer 1: neither the camera (layer 0) nor the lights (shadow views) show it.
    let hidden = render(gpu, Draw::FixedOnLayer1);
    let d = gpu.assert_images_match(
        "layers_surface_hidden",
        &empty,
        &hidden,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "surface instances on layer 1 vs empty scene: max {} / 255",
        d.max
    );
}

/// Same, for the built-in material's path (no `InstancedMaterial`).
#[prism_test]
fn builtin_instances_respect_render_layers(gpu: &mut GpuTestContext) {
    setup(gpu);
    let empty = render(gpu, Draw::Nothing);
    let builtin = render(gpu, Draw::Builtin { layer1: false });
    gpu.assert_images_differ("layers_control_builtin", &empty, &builtin);
    let hidden = render(gpu, Draw::Builtin { layer1: true });
    let d = gpu.assert_images_match(
        "layers_builtin_hidden",
        &empty,
        &hidden,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "built-in instances on layer 1 vs empty scene: max {} / 255",
        d.max
    );
}
