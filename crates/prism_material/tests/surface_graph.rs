//! Materials that read compute output in the same frame (prism-aov.23 and prism-aov.15).
//!
//! `OffsetMat` offsets the sphere by `offsets[0].xyz` in `vertex()`, in **every** pass (main,
//! prepass and shadows). A `FrameEnd` job "spoils" the buffer at the end of each frame (`BAD`);
//! a job that writes `GOOD` must run before every read in the next frame. The image must be
//! **bit for bit** equal to that of the same material with the buffer held at `GOOD`.
//!
//! - **aov.23 (A9):** the writer at `BeforePrepass` feeds the same frame's shadows. The lights
//!   are tested separately: jobs without `#[view]` in per-view stages run once per root view,
//!   including the auxiliary views of point lights (which run before the camera); with both
//!   lights, the point light's faces would write the buffer before the directional shadow and
//!   hide its ordering. Control: the writer at `AfterMainPass` is seen late (proves that the
//!   comparison sees the ordering and that each stage's commands are queued at the stage's
//!   position, `prism_bevy_compat::render::submit`).
//! - **aov.15:** the material is a consumer in the graph; the writer **without** a `GpuStage`
//!   is inferred before it (`FrameStart`) and feeds main, prepass (depth + normal + motion +
//!   SSAO) and shadows in the same frame. An explicit writer after the read shows up in the
//!   `MaterialGraphReport`.
//!
//!   cargo test -p prism_material --test surface_graph

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::{GpuBuffer, GpuTexture};
use prism_material::consumer::{MaterialConsumer, MaterialGraphReport, consumer_stage};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/set_offset.wesl")]
struct SetOffset {
    #[storage(write)]
    out: GpuBuffer<Vec4>,
    #[uniform]
    value: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/offset.wesl")]
struct OffsetMat {
    #[param]
    base_color: Vec4,
    #[storage(read)]
    offsets: GpuBuffer<Vec4>,
}

/// Main pass only, with a texture written by a kernel: consumer at `AfterPrepass`.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/none.wesl", prepass = false, shadows = false)]
struct MainOnly {
    #[param]
    k: f32,
    #[texture]
    field: GpuTexture,
    #[storage(read)]
    data: GpuBuffer<u32>,
}

const GOOD: Vec4 = Vec4::ZERO;
/// Offsets the sphere sideways: the shadow (and the sphere itself) move.
const BAD: Vec4 = Vec4::new(0.9, 0.0, -0.4, 0.0);

/// Which preview light casts a shadow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shadows {
    /// Both (the preview default).
    Both,
    /// `per_view_shadow_pass` (in the camera's `Core3d`).
    Directional,
    /// `shared_shadow_pass` (in the auxiliary views' `Core3d`).
    Point,
}

/// When the job that writes `GOOD` runs (`None`: no jobs; the buffer keeps its initial value;
/// `Some(None)`: stage inferred by the graph).
type Writer = Option<Option<GpuStage>>;

fn spawn_jobs(world: &mut World, buf: &GpuBuffer<Vec4>, stage: Option<GpuStage>) {
    let mut good = world.spawn((
        SetOffset {
            out: buf.clone(),
            value: GOOD,
        },
        Dispatch::per_element(buf),
        GpuLabel::new("write_good"),
    ));
    if let Some(s) = stage {
        good.insert(s);
    }
    world.spawn((
        SetOffset {
            out: buf.clone(),
            value: BAD,
        },
        Dispatch::per_element(buf),
        GpuStage::FrameEnd,
        GpuLabel::new("reset_bad"),
    ));
}

fn despawn_jobs(gpu: &mut GpuTestContext) {
    let world = gpu.world_mut();
    let jobs: Vec<Entity> = world
        .query_filtered::<Entity, With<SetOffset>>()
        .iter(world)
        .collect();
    for e in jobs {
        world.despawn(e);
    }
    gpu.update();
}

fn render(
    gpu: &mut GpuTestContext,
    settings: &PreviewSettings,
    shadows: Shadows,
    initial: Vec4,
    writer: Writer,
    casters: bool,
) -> Rgba8Image {
    let buf = gpu.buffer(vec![initial]);
    gpu.render_preview_with(PreviewScene::Sphere, settings, |world, anchors| {
        let mut q = world.query::<&mut DirectionalLight>();
        for mut l in q.iter_mut(world) {
            l.shadow_maps_enabled = shadows != Shadows::Point;
        }
        let mut q = world.query::<&mut PointLight>();
        for mut l in q.iter_mut(world) {
            l.shadow_maps_enabled = shadows != Shadows::Directional;
        }
        let mat = world.resource_mut::<Assets<OffsetMat>>().add(OffsetMat {
            base_color: Vec4::new(0.8, 0.3, 0.2, 1.0),
            offsets: buf.clone(),
        });
        for t in &anchors.transforms {
            let mut e = world.spawn((
                Mesh3d(anchors.sphere.clone()),
                MeshMaterial3d(mat.clone()),
                *t,
            ));
            if !casters {
                e.insert(NotShadowCaster);
            }
        }
        if let Some(stage) = writer {
            spawn_jobs(world, &buf, stage);
        }
    })
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<SetOffset>();
    gpu.app().add_surface_material::<OffsetMat>();
}

#[test]
fn consumer_stage_follows_passes() {
    assert_eq!(consumer_stage(&OffsetMat::info()), GpuStage::BeforePrepass);
    assert_eq!(consumer_stage(&MainOnly::info()), GpuStage::AfterPrepass);
    // `gpu_reads` = the buffer and the compute texture.
    let m = MainOnly {
        k: 0.0,
        field: GpuTexture(Handle::default()),
        data: GpuBuffer::from_handle(Handle::default()),
    };
    assert_eq!(m.gpu_reads().len(), 2);
}

// ---------------------------------------------------------------------------
// prism-aov.23 (A9)
// ---------------------------------------------------------------------------

#[prism_test]
fn before_prepass_job_feeds_shadow_passes_same_frame(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings::default();
    for (label, sh) in [
        ("directional", Shadows::Directional),
        ("point", Shadows::Point),
    ] {
        let reference = render(gpu, &s, sh, GOOD, None, true);
        let fed = render(gpu, &s, sh, BAD, Some(Some(GpuStage::BeforePrepass)), true);
        gpu.assert_images_match(
            &format!("before_prepass_feeds_{label}_shadow"),
            &reference,
            &fed,
            Tolerance::Exact,
        );
        // Controls: the shadow is in frame (the point one is faint: > 2 in ≥ 1 %)...
        let no_shadow = render(gpu, &s, sh, GOOD, None, false);
        let d = ImageDiff::compute(&reference, &no_shadow);
        println!("control {label}_shadow_visible: {d}");
        assert!(
            d.fraction_over(2) >= 0.01,
            "{label}: shadow not visible: {d}"
        );
        // ... and a writer that runs after all passes is seen late.
        let late = render(gpu, &s, sh, BAD, Some(Some(GpuStage::AfterMainPass)), true);
        gpu.assert_images_differ(
            &format!("{label}_after_main_pass_is_late"),
            &reference,
            &late,
        );
    }
}

// ---------------------------------------------------------------------------
// prism-aov.15
// ---------------------------------------------------------------------------

#[prism_test]
fn material_reads_compute_output_same_frame(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        prepass: PrepassSet {
            motion_vector: true,
            ..PrepassSet::DEPTH_NORMAL_SSAO
        },
        ..default()
    };
    // The graph: one consumer node per asset, the writer inferred before it, no lag.
    let buf = gpu.buffer(vec![BAD]);
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<OffsetMat>>()
        .add(OffsetMat {
            base_color: Vec4::ONE,
            offsets: buf.clone(),
        });
    spawn_jobs(gpu.world_mut(), &buf, None);
    gpu.update_n(3);
    let label = {
        let world = gpu.world_mut();
        let found: Vec<MaterialConsumer> = world
            .query::<&MaterialConsumer>()
            .iter(world)
            .filter(|c| c.asset == mat.id().untyped())
            .cloned()
            .collect();
        assert_eq!(found.len(), 1, "one consumer per material asset");
        found[0].label.clone()
    };
    {
        let graph = gpu.world().resource::<PrismGraph>();
        println!("{}", graph.to_dot());
        let c = graph.find(&label).expect("consumer in the graph");
        let w = graph.find("write_good").expect("writer in the graph");
        assert_eq!(graph.plan(c).stage, GpuStage::BeforePrepass);
        let wp = graph.plan(w);
        assert!(wp.inferred && wp.stage == GpuStage::FrameStart, "{wp:?}");
        assert!(graph.depends_on(c, w), "the consumer depends on the writer");
        let report = gpu.world().resource::<MaterialGraphReport>();
        assert!(report.lagging.is_empty(), "{report:?}");
    }

    despawn_jobs(gpu);
    // Writer without a stage: the graph puts it before the consumer.
    let reference = render(gpu, &s, Shadows::Both, GOOD, None, true);
    let fed = render(gpu, &s, Shadows::Both, BAD, Some(None), true);
    gpu.assert_images_match(
        "inferred_writer_feeds_material",
        &reference,
        &fed,
        Tolerance::Exact,
    );

    // Explicit writer after the read: one frame of lag, detected and visible.
    despawn_jobs(gpu);
    spawn_jobs(gpu.world_mut(), &buf, Some(GpuStage::AfterMainPass));
    gpu.update_n(3);
    let report = gpu.world().resource::<MaterialGraphReport>().clone();
    assert!(
        report
            .lagging
            .iter()
            .any(|(c, w)| *c == label && w.contains("write_good")),
        "{report:?}"
    );
    despawn_jobs(gpu);
    // Directional light only: with the point light, the auxiliary views would run the job
    // before the camera.
    let reference = render(gpu, &s, Shadows::Directional, GOOD, None, true);
    let late = render(
        gpu,
        &s,
        Shadows::Directional,
        BAD,
        Some(Some(GpuStage::AfterMainPass)),
        true,
    );
    gpu.assert_images_differ("late_writer_lags", &reference, &late);
}
