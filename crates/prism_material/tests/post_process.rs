//! `PostProcessMaterial` (Phase 5 §3.2–3.5, prism-0cz.4): Prism's post-processing executor.
//!
//! - `post_vignette_matches_bevy`: a user-written vignette (the formula of Bevy's `Vignette`)
//!   at `BeforeTonemap` = Bevy's `Vignette` with the same parameters, ≤ 1/255.
//! - `post_outline_edges`: depth + normal outline on `SpheresRow` (golden); edges on the spheres'
//!   silhouettes; control without the effect has 0 edge pixels.
//! - `post_weight_zero`: weight 0 (`#[weight]` field or the camera's `PostWeight`) = no effect
//!   (0/255); weight 0.5 lands between the two.
//! - `post_order`: two non-commutative effects (scale and add): A,B ≠ B,A, each order = golden.
//! - `post_missing_prepass`: `reads(normal)` on a camera without `NormalPrepass`: one warning,
//!   effect skipped, normal frame. `post_msaa_skipped`: `reads(..)` with MSAA (decision P4): same.
//! - `post_core2d`: an effect on a `Camera2d` (`core = "both"`).
//! - `post_params_no_new_pipeline`: changing only parameters creates no pipeline (`prism_post_*` +0).
//!
//!   cargo test -p prism_material --test post_process

use bevy::camera::RenderTarget;
use bevy::post_process::effect_stack::Vignette;
use bevy::prelude::*;
use prism_bevy_compat::pipelines;
use prism_bevy_compat::schedule::RenderApp;
use prism_material::post::PostPipelineCount;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test, row_materials,
};

/// Bevy's `Vignette`, written by the user (`assets/post/vignette.wesl`).
#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/vignette.wesl", name = "vignette_user", stage = BeforeTonemap)]
struct VignetteUser {
    #[param]
    intensity: f32,
    #[param]
    radius: f32,
    #[param]
    smoothness: f32,
    #[param]
    roundness: f32,
    #[param]
    center: Vec2,
    #[param]
    edge_compensation: f32,
    #[param]
    color: LinearRgba,
    #[weight]
    weight: f32,
}

impl VignetteUser {
    fn from_bevy(v: &Vignette) -> Self {
        Self {
            intensity: v.intensity,
            radius: v.radius,
            smoothness: v.smoothness,
            roundness: v.roundness,
            center: v.center,
            edge_compensation: v.edge_compensation,
            // Bevy 0.20.1 sends the color's **sRGB** components to the shader
            // (`color.to_srgba().to_vec4()`, effect_stack/mod.rs), not the linear ones.
            color: {
                let c = v.color.to_srgba();
                LinearRgba::new(c.red, c.green, c.blue, c.alpha)
            },
            weight: 1.0,
        }
    }
}

/// Depth + normal outline (`assets/post/outline.wesl`).
#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/outline.wesl", reads(depth, normal))]
struct Outline {
    #[param]
    color: LinearRgba,
    #[param]
    thickness: f32,
    #[param]
    depth_threshold: f32,
    #[param]
    normal_threshold: f32,
    #[variant]
    use_normals: bool,
}

impl Default for Outline {
    fn default() -> Self {
        Self {
            color: LinearRgba::rgb(1.0, 0.0, 1.0),
            thickness: 1.0,
            depth_threshold: 0.05,
            normal_threshold: 0.8,
            use_normals: true,
        }
    }
}

/// `c × scale` (`assets/post/grade.wesl`).
#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/grade.wesl", name = "grade_scale", core = "both")]
struct GradeScale {
    #[param]
    scale: f32,
    #[order]
    order: i32,
}

/// `c + lift` (`assets/post/lift.wesl`).
#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/lift.wesl", name = "grade_lift", core = "both")]
struct GradeLift {
    #[param]
    lift: LinearRgba,
    #[order]
    order: i32,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_post_process_material::<VignetteUser>()
        .add_post_process_material::<Outline>()
        .add_post_process_material::<GradeScale>()
        .add_post_process_material::<GradeLift>();
}

fn spheres(gpu: &mut GpuTestContext, s: &PreviewSettings) -> Rgba8Image {
    gpu.render_preview_with(PreviewScene::SpheresRow, s, |world, anchors| {
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(AlphaMode::Opaque, 1.0, None))
        {
            let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
            world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
        }
    })
}

fn bevy_vignette() -> Vignette {
    Vignette {
        intensity: 0.8,
        radius: 0.6,
        smoothness: 3.0,
        center: Vec2::new(0.45, 0.55),
        color: Color::srgb(0.1, 0.0, 0.2),
        ..default()
    }
}

#[prism_test]
fn post_vignette_matches_bevy(gpu: &mut GpuTestContext) {
    setup(gpu);
    let v = bevy_vignette();
    let bevy = spheres(gpu, &PreviewSettings::default().post(v.clone()));
    let prism = spheres(
        gpu,
        &PreviewSettings::default().post(VignetteUser::from_bevy(&v)),
    );
    gpu.assert_images_match(
        "post_vignette_matches_bevy",
        &bevy,
        &prism,
        Tolerance::MaxDiff { max: 1, mean: 0.05 },
    );
    let plain = spheres(gpu, &PreviewSettings::default());
    gpu.assert_images_differ("post_vignette_control", &prism, &plain);
}

/// Pixels exactly the edge color (magenta).
fn edge_pixels(img: &Rgba8Image) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for y in 0..img.height {
        for x in 0..img.width {
            if img.pixel(x, y)[..3] == [255, 0, 255] {
                out.push((x, y));
            }
        }
    }
    out
}

fn depth_normal() -> PreviewSettings {
    PreviewSettings {
        prepass: PrepassSet {
            depth: true,
            normal: true,
            ..PrepassSet::NONE
        },
        ..default()
    }
}

#[prism_test]
fn post_outline_edges(gpu: &mut GpuTestContext) {
    setup(gpu);
    let with = spheres(gpu, &depth_normal().post(Outline::default()));
    gpu.assert_golden("post_outline_edges", &with, Tolerance::Exact);
    let again = spheres(gpu, &depth_normal().post(Outline::default()));
    gpu.assert_images_match("post_outline_repeat", &with, &again, Tolerance::Exact);
    let plain = spheres(gpu, &depth_normal());
    let edges = edge_pixels(&with);
    assert_eq!(edge_pixels(&plain).len(), 0, "control has no edges");
    // The middle row of the image crosses the three spheres: edges on the silhouettes, not inside.
    let row: Vec<u32> = edges
        .iter()
        .filter(|(_, y)| *y == 150)
        .map(|(x, _)| *x)
        .collect();
    println!(
        "post_outline_edges: {} edge pixels; on row 150: {row:?}",
        edges.len()
    );
    assert!(edges.len() > 400, "too few edges: {}", edges.len());
    assert!(row.len() >= 4, "silhouettes on row 150: {row:?}");
    // Outside the edges, the image is the same.
    let mut outside = 0;
    for y in 0..with.height {
        for x in 0..with.width {
            let (a, b) = (with.pixel(x, y), plain.pixel(x, y));
            if a[..3] != [255, 0, 255] && a != b {
                outside += 1;
            }
        }
    }
    assert_eq!(outside, 0, "pixels changed outside the edges");
    // Depth only (without the normals variant): fewer edges, another pipeline.
    let depth_only = spheres(
        gpu,
        &depth_normal().post(Outline {
            use_normals: false,
            ..default()
        }),
    );
    let n = edge_pixels(&depth_only).len();
    assert!(
        n > 0 && n < edges.len(),
        "depth only: {n} vs {}",
        edges.len()
    );
}

#[prism_test]
fn post_weight_zero(gpu: &mut GpuTestContext) {
    setup(gpu);
    let v = VignetteUser::from_bevy(&bevy_vignette());
    let plain = spheres(gpu, &PreviewSettings::default());
    let zero = spheres(
        gpu,
        &PreviewSettings::default().post(VignetteUser {
            weight: 0.0,
            ..v.clone()
        }),
    );
    gpu.assert_images_match("post_weight_zero_field", &plain, &zero, Tolerance::Exact);
    let camera_zero = spheres(
        gpu,
        &PreviewSettings::default().post((v.clone(), PostWeight(0.0))),
    );
    gpu.assert_images_match(
        "post_weight_zero_camera",
        &plain,
        &camera_zero,
        Tolerance::Exact,
    );
    let full = spheres(gpu, &PreviewSettings::default().post(v.clone()));
    let half = spheres(
        gpu,
        &PreviewSettings::default().post((v.clone(), PostWeight(0.5))),
    );
    let (to_plain, to_full) = (
        ImageDiff::compute(&half, &plain),
        ImageDiff::compute(&half, &full),
    );
    let full_plain = ImageDiff::compute(&full, &plain);
    println!("weight 0.5: to no-effect {to_plain}; to weight 1 {to_full}; 1 × 0: {full_plain}");
    assert!(to_plain.max > 0 && to_full.max > 0);
    assert!(to_plain.max < full_plain.max && to_full.max < full_plain.max);
}

fn grades(scale_order: i32, lift_order: i32) -> PreviewSettings {
    PreviewSettings::default().post((
        GradeScale {
            scale: 0.5,
            order: scale_order,
        },
        GradeLift {
            lift: LinearRgba::rgb(0.25, 0.25, 0.25),
            order: lift_order,
        },
    ))
}

#[prism_test]
fn post_order(gpu: &mut GpuTestContext) {
    setup(gpu);
    let scale_then_lift = spheres(gpu, &grades(0, 1));
    let lift_then_scale = spheres(gpu, &grades(1, 0));
    gpu.assert_golden("post_order_scale_lift", &scale_then_lift, Tolerance::Exact);
    gpu.assert_golden("post_order_lift_scale", &lift_then_scale, Tolerance::Exact);
    gpu.assert_images_differ("post_order_ab_ba", &scale_then_lift, &lift_then_scale);
    // Order tie: by name (`grade_lift` < `grade_scale`) = add, then scale.
    let tie = spheres(gpu, &grades(0, 0));
    gpu.assert_images_match("post_order_tie", &tie, &lift_then_scale, Tolerance::Exact);
}

#[prism_test]
fn post_missing_prepass(gpu: &mut GpuTestContext) {
    setup(gpu);
    let depth_only = PreviewSettings {
        prepass: PrepassSet {
            depth: true,
            ..PrepassSet::NONE
        },
        ..default()
    };
    let plain = spheres(gpu, &depth_only);
    let with = spheres(gpu, &depth_only.clone().post(Outline::default()));
    gpu.assert_images_match("post_missing_prepass", &plain, &with, Tolerance::Exact);
    let warnings = gpu.logs_containing("post-processing `outline` skipped");
    assert_eq!(warnings.len(), 1, "one warning per camera: {warnings:?}");
    assert!(
        warnings[0].message.contains("NormalPrepass"),
        "{:?}",
        warnings[0]
    );
}

#[prism_test]
fn post_msaa_skipped(gpu: &mut GpuTestContext) {
    setup(gpu);
    let msaa = PreviewSettings {
        msaa: Msaa::Sample4,
        ..depth_normal()
    };
    let plain = spheres(gpu, &msaa);
    let with = spheres(gpu, &msaa.clone().post(Outline::default()));
    gpu.assert_images_match("post_msaa_skipped", &plain, &with, Tolerance::Exact);
    let warnings = gpu.logs_containing("post-processing `outline` skipped");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].message.contains("Msaa"), "{:?}", warnings[0]);
    // Without `reads(..)`, the post-processing runs with MSAA.
    let lifted = spheres(
        gpu,
        &msaa.clone().post(GradeLift {
            lift: LinearRgba::rgb(0.25, 0.25, 0.25),
            order: 0,
        }),
    );
    gpu.assert_images_differ("post_msaa_no_reads", &plain, &lifted);
}

#[prism_test]
fn post_core2d(gpu: &mut GpuTestContext) {
    setup(gpu);
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            64,
            64,
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let render = |gpu: &mut GpuTestContext, post: bool| {
        let mut e = gpu.world_mut().spawn((
            Camera2d,
            Camera {
                clear_color: ClearColorConfig::Custom(Color::srgb(0.2, 0.4, 0.6)),
                ..default()
            },
            RenderTarget::Image(target.clone().into()),
            bevy::core_pipeline::tonemapping::Tonemapping::None,
            Msaa::Off,
        ));
        if post {
            e.insert(GradeScale {
                scale: 0.5,
                order: 0,
            });
        }
        let id = e.id();
        let img = gpu.capture_target(&target);
        gpu.world_mut().despawn(id);
        img
    };
    let plain = render(gpu, false);
    let half = render(gpu, true);
    let to_lin = |v: u8| Color::srgb_u8(v, v, v).to_linear().red;
    let (a, b) = (plain.pixel(32, 32), half.pixel(32, 32));
    for c in 0..3 {
        let expected = to_lin(a[c]) * 0.5;
        assert!(
            (to_lin(b[c]) - expected).abs() < 0.01,
            "channel {c}: {a:?} → {b:?}"
        );
    }
}

#[prism_test]
fn post_params_no_new_pipeline(gpu: &mut GpuTestContext) {
    setup(gpu);
    let a = spheres(
        gpu,
        &PreviewSettings::default().post(VignetteUser::from_bevy(&bevy_vignette())),
    );
    let count = |gpu: &mut GpuTestContext| {
        let render = gpu.app().sub_app(RenderApp);
        pipelines::snapshot(render.world()).count("prism_post_vignette_user")
    };
    let before = count(gpu);
    assert_eq!(before, 1);
    let mut v = VignetteUser::from_bevy(&bevy_vignette());
    v.intensity = 0.3;
    v.radius = 0.9;
    let b = spheres(gpu, &PreviewSettings::default().post(v));
    gpu.assert_images_differ("post_params_changed", &a, &b);
    assert_eq!(
        count(gpu),
        before,
        "+0 pipelines when changing only parameters"
    );
    assert_eq!(
        gpu.world().resource::<PostPipelineCount>().get(),
        before,
        "main world counter"
    );
}
