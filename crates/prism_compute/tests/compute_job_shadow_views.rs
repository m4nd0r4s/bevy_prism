//! prism-aov.44 (Phase 4, wave 3): `RunInShadowViews` for `ComputeJob` (reflection).
//!
//! A `ComputeJob` whose shader declares per-view resources in `@group(1)` (`PrismViewInfo` and
//! Bevy's `View`, recognized by type) runs per view like a typed `#[view]` kernel: with
//! `RunInShadowViews`, also in each directional cascade of the cameras and in each face of the
//! point lights. The runs `[camera, cascade, point face, spot]` must match those of the typed
//! kernel `CountKinds` in the same scene (`tests/shadow_views.rs`, v0.3.2), which runs alongside
//! as the reference. Control: the same `ComputeJob` without `RunInShadowViews` runs only on cameras.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP` and passes.
//!
//!   cargo test -p prism_compute --test compute_job_shadow_views

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::load_kernel_asset;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

/// The typed reference (the same as in `shadow_views.rs`).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/count_kinds.wesl", entry = "main")]
struct CountKinds {
    #[storage(read_write, atomic)]
    counter: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    seen: GpuBuffer<u32>,
    #[view(info)]
    info: ViewBinding,
}

const LIGHTS: usize = 3;
/// Cameras that run the per-view jobs (plus one with `NoPrismViewJobs`).
const CAMERAS: usize = 2;

/// The `shadow_views.rs` scene: 3 shadow-casting point lights, 1 directional (4 cascades per
/// camera), 2 cameras with jobs and 1 with `NoPrismViewJobs`.
fn scene(gpu: &mut GpuTestContext) {
    let world = gpu.world_mut();
    let cube = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(1.0, 1.0, 1.0));
    let plane = world
        .resource_mut::<Assets<Mesh>>()
        .add(Plane3d::default().mesh().size(10.0, 10.0));
    let mat = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    world.spawn((
        Mesh3d(cube),
        MeshMaterial3d(mat.clone()),
        Transform::from_xyz(0.0, 0.5, 0.0),
    ));
    world.spawn((Mesh3d(plane), MeshMaterial3d(mat)));
    for i in 0..LIGHTS {
        let a = i as f32 * std::f32::consts::TAU / LIGHTS as f32;
        world.spawn((
            PointLight {
                shadow_maps_enabled: true,
                intensity: 100_000.0,
                range: 20.0,
                ..default()
            },
            Transform::from_xyz(2.0 * a.cos(), 2.0, 2.0 * a.sin()),
        ));
    }
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(3.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    for i in 0..=CAMERAS {
        let target = world
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                64,
                64,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
        let mut cam = world.spawn((
            Camera3d::default(),
            Camera {
                order: i as isize,
                ..default()
            },
            RenderTarget::Image(target.into()),
            Transform::from_xyz(0.0, 3.0, 6.0 + i as f32).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        if i == 0 {
            cam.insert(NoPrismViewJobs);
        }
    }
}

/// A job's counters: runs per view kind and the kind seen in each slot.
struct Counters {
    counter: GpuBuffer<u32>,
    seen: GpuBuffer<u32>,
}

impl Counters {
    fn new(gpu: &mut GpuTestContext) -> Self {
        Self {
            counter: gpu.buffer(vec![0u32; 4]),
            seen: gpu.buffer(vec![0u32; 64]),
        }
    }
}

fn dyn_job(kernel: &Handle<KernelAsset>, c: &Counters, name: &'static str) -> ComputeJob {
    ComputeJob::new(kernel.clone())
        .bind("counter", &c.counter)
        .bind("seen", &c.seen)
        .named(name)
}

#[prism_test]
fn compute_job_shadow_views(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<CountKinds>();
    scene(gpu);
    let kernel = load_kernel_asset(gpu.world_mut(), "shaders/dyn_count_kinds.wesl#main");
    let typed = Counters::new(gpu);
    let dynamic = Counters::new(gpu);
    let camera_only = Counters::new(gpu);
    gpu.spawn((
        CountKinds {
            counter: typed.counter.clone(),
            seen: typed.seen.clone(),
            info: ViewBinding,
        },
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunInShadowViews,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    let job = gpu.spawn((
        dyn_job(&kernel, &dynamic, "dyn_count_kinds"),
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunInShadowViews,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    // No `GpuStage`: the per-view scope puts the job in a per-camera stage.
    let job_camera_only = gpu.spawn((
        dyn_job(&kernel, &camera_only, "dyn_count_kinds_camera"),
        Dispatch::threads(1),
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.update_n(30);
    for e in [job, job_camera_only] {
        let status = gpu.world_mut().entity(e).get::<JobStatus>().cloned();
        assert_eq!(status, Some(JobStatus::Ready), "job {e}: {status:?}");
    }
    let read = |gpu: &mut GpuTestContext, c: &Counters| gpu.read(&c.counter);
    let (t0, d0, c0) = (
        read(gpu, &typed),
        read(gpu, &dynamic),
        read(gpu, &camera_only),
    );
    gpu.update_n(10);
    let (t1, d1, c1) = (
        read(gpu, &typed),
        read(gpu, &dynamic),
        read(gpu, &camera_only),
    );
    let delta =
        |a: &[u32], b: &[u32]| -> Vec<u32> { a.iter().zip(b).map(|(x, y)| y - x).collect() };
    let (dt, dd, dc) = (delta(&t0, &t1), delta(&d0, &d1), delta(&c0, &c1));
    println!("typed      [camera, cascade, point face, spot]: {dt:?}");
    println!("ComputeJob [camera, cascade, point face, spot]: {dd:?}");
    println!("ComputeJob without RunInShadowViews: {dc:?}");
    // The reads run extra frames between one counter and the next: compare the per-frame ratios.
    let frames = dd[0] / CAMERAS as u32;
    assert!(frames >= 10, "{dd:?}");
    assert_eq!(
        dd,
        vec![
            CAMERAS as u32 * frames,
            4 * CAMERAS as u32 * frames,
            6 * LIGHTS as u32 * frames,
            0
        ]
    );
    let ft = dt[0] / CAMERAS as u32;
    let per_frame = |d: &[u32], f: u32| d.iter().map(|x| x / f.max(1)).collect::<Vec<_>>();
    assert_eq!(
        per_frame(&dd, frames),
        per_frame(&dt, ft),
        "ComputeJob ≠ typed kernel: {dd:?} vs {dt:?}"
    );
    assert!(dc[0] > 0 && dc[1..].iter().all(|&x| x == 0), "{dc:?}");
    // Slots: cameras first, then the cascades, then the faces; same as the typed kernel's.
    let n = CAMERAS + 4 * CAMERAS + 6 * LIGHTS;
    let expected: Vec<u32> = (0..n)
        .map(|i| match i {
            i if i < CAMERAS => 1,
            i if i < CAMERAS + 4 * CAMERAS => 2,
            _ => 3,
        })
        .collect();
    let (st, sd, sc) = (
        gpu.read(&typed.seen),
        gpu.read(&dynamic.seen),
        gpu.read(&camera_only.seen),
    );
    assert_eq!(&sd[..n], &expected[..], "slots: {sd:?}");
    assert!(sd[n..].iter().all(|&k| k == 0), "slots: {sd:?}");
    assert_eq!(sd, st, "ComputeJob slots ≠ typed slots");
    let cams: Vec<u32> = (0..64).map(|i| u32::from(i < CAMERAS)).collect();
    assert_eq!(sc, cams, "without RunInShadowViews: only the camera slots");
}

/// A `ComputeJob` with per-view bindings in a global stage is an error (like the typed `#[view]`).
#[prism_test]
fn compute_job_view_in_global_stage_is_error(gpu: &mut GpuTestContext) {
    scene(gpu);
    let kernel = load_kernel_asset(gpu.world_mut(), "shaders/dyn_count_kinds.wesl#main");
    let c = Counters::new(gpu);
    let job = gpu.spawn((
        dyn_job(&kernel, &c, "dyn_global"),
        Dispatch::threads(1),
        GpuStage::FrameStart,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.update_n(20);
    let status = gpu.world_mut().entity(job).get::<JobStatus>().cloned();
    let Some(JobStatus::Error(msg)) = status else {
        panic!("expected an error: {status:?}");
    };
    println!("error: {msg}");
    assert!(msg.contains("global stage"), "{msg}");
    assert_eq!(gpu.read(&c.counter), vec![0u32; 4]);
}
