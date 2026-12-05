//! prism-aov.37: jobs without `#[view]` (global) in the per-view stages run **once per frame**,
//! with several cameras and several shadow-casting point lights (each with 6 auxiliary views, which
//! `camera_driver` runs before the cameras). Counted with `atomicAdd` in one slot per stage. A
//! `#[view]` kernel runs once per camera, never in the auxiliary views nor in a camera with
//! `NoPrismViewJobs`.
//!
//! v0.3.2 (prism-aov.41): with `RunInShadowViews`, the same `#[view]` job also runs in each
//! directional cascade of the cameras and in each face of the point lights, with the view's slot
//! and kind in `#[view(info)]`.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP` and passes.
//!
//!   cargo test -p prism_compute --test shadow_views

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use prism_bevy_compat::render::{RootNonCameraView, TextureFormat};
use prism_bevy_compat::schedule::RenderApp;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/count_slot.wesl", entry = "main")]
struct CountSlot {
    #[storage(read_write, atomic)]
    counter: GpuBuffer<u32>,
    #[uniform]
    slot: UVec4,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/count_view.wesl", entry = "main")]
struct CountView {
    #[storage(read_write, atomic)]
    counter: GpuBuffer<u32>,
    #[view]
    view: ViewBinding,
}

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
        // The first camera (the one that runs first) gets no per-view jobs.
        if i == 0 {
            cam.insert(NoPrismViewJobs);
        }
    }
}

fn auxiliary_views(gpu: &mut GpuTestContext) -> usize {
    let render = gpu.app().sub_app_mut(RenderApp).world_mut();
    render
        .query_filtered::<Entity, With<RootNonCameraView>>()
        .iter(render)
        .count()
}

/// Pauses or resumes every job. The pause takes effect at the next frame's extraction, for all the
/// jobs at once, so the counters of one window of frames are comparable.
fn set_paused(gpu: &mut GpuTestContext, jobs: &[Entity], paused: bool) {
    for &job in jobs {
        let mut e = gpu.world_mut().entity_mut(job);
        if paused {
            e.insert(Paused);
        } else {
            e.remove::<Paused>();
        }
    }
}

#[prism_test]
fn global_jobs_run_once_per_frame_with_point_light_shadows(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<CountSlot>();
    gpu.add_kernel::<CountView>();
    scene(gpu);
    let mut jobs = Vec::new();
    let per_camera = gpu.buffer(vec![0u32; 1]);
    jobs.push(gpu.spawn((
        CountView {
            counter: per_camera.clone(),
            view: ViewBinding,
        },
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    )));
    let every = gpu.buffer(vec![0u32; GpuStage::ALL.len()]);
    let once = gpu.buffer(vec![0u32; GpuStage::ALL.len()]);
    for (i, stage) in GpuStage::ALL.into_iter().enumerate() {
        let slot = UVec4::new(i as u32, 0, 0, 0);
        jobs.push(gpu.spawn((
            CountSlot {
                counter: every.clone(),
                slot,
            },
            Dispatch::threads(1),
            stage,
            RunEvery::Frame,
            PipelinePolicy::BlockOnFirstUse,
        )));
        gpu.spawn((
            CountSlot {
                counter: once.clone(),
                slot,
            },
            Dispatch::threads(1),
            stage,
            RunOnce,
            PipelinePolicy::BlockOnFirstUse,
        ));
    }
    gpu.update_n(30);
    // The scene really has auxiliary views (6 per shadow-casting point light).
    let aux = auxiliary_views(gpu);
    println!("auxiliary views: {aux}; cameras: {CAMERAS}");
    assert!(aux >= LIGHTS, "no auxiliary shadow views: {aux}");

    // Every read takes a variable number of frames (the readback is asynchronous and its latency
    // moves under machine load), and the jobs keep counting while it waits. The counters are
    // therefore read with the jobs paused, so all of them describe the same frames
    // (prism-3xc.18: the two reads used to drift apart by a frame or two under load).
    set_paused(gpu, &jobs, true);
    gpu.update_n(3);
    let a = gpu.read(&every);
    let va = gpu.read(&per_camera)[0];
    set_paused(gpu, &jobs, false);
    gpu.update_n(20);
    set_paused(gpu, &jobs, true);
    gpu.update_n(3);
    let b = gpu.read(&every);
    let vb = gpu.read(&per_camera)[0];
    let delta: Vec<u32> = a.iter().zip(&b).map(|(x, y)| y - x).collect();
    println!("runs per stage in {} frames: {delta:?}", delta[0]);
    assert!(
        delta[0] >= 19,
        "FrameStart did not run every frame: {delta:?}"
    );
    for (stage, d) in GpuStage::ALL.into_iter().zip(&delta) {
        assert_eq!(
            *d, delta[0],
            "{stage:?} did not run 1× per frame: {delta:?}"
        );
    }
    // `#[view]`: once per camera with per-view jobs, per frame.
    println!("#[view]: {} runs", vb - va);
    assert_eq!(
        vb - va,
        CAMERAS as u32 * delta[0],
        "#[view] did not run 1× per camera (excluding the auxiliary views and the excluded camera)"
    );
    let o = gpu.read(&once);
    println!("RunOnce per stage: {o:?}");
    assert_eq!(
        o,
        vec![1u32; GpuStage::ALL.len()],
        "RunOnce per stage: {o:?}"
    );
}

#[prism_test]
fn shadow_view_jobs_run_in_cascades_and_point_faces(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<CountKinds>();
    scene(gpu);
    // A directional light with 4 cascades (per camera).
    gpu.world_mut().spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(3.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let counter = gpu.buffer(vec![0u32; 4]);
    let seen = gpu.buffer(vec![0u32; 64]);
    let camera_only = gpu.buffer(vec![0u32; 4]);
    let seen_camera_only = gpu.buffer(vec![0u32; 64]);
    gpu.spawn((
        CountKinds {
            counter: counter.clone(),
            seen: seen.clone(),
            info: ViewBinding,
        },
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunInShadowViews,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.spawn((
        CountKinds {
            counter: camera_only.clone(),
            seen: seen_camera_only,
            info: ViewBinding,
        },
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.update_n(30);
    let a = gpu.read(&counter);
    let c0 = gpu.read(&camera_only);
    gpu.update_n(10);
    let b = gpu.read(&counter);
    let c1 = gpu.read(&camera_only);
    // (the reads run extra frames: compare the ratios, on the same counter)
    let d: Vec<u32> = a.iter().zip(&b).map(|(x, y)| y - x).collect();
    let dc: Vec<u32> = c0.iter().zip(&c1).map(|(x, y)| y - x).collect();
    println!("runs [camera, cascade, point face, spot]: {d:?}");
    println!("without RunInShadowViews: {dc:?}");
    // Per frame: 2 cameras with jobs (the third has `NoPrismViewJobs`), 4 cascades each, 6 faces
    // per point light.
    let frames = d[0] / CAMERAS as u32;
    assert!(frames >= 10, "{d:?}");
    assert_eq!(
        d,
        vec![
            CAMERAS as u32 * frames,
            4 * CAMERAS as u32 * frames,
            6 * LIGHTS as u32 * frames,
            0
        ]
    );
    assert!(dc[0] > 0 && dc[1..].iter().all(|&x| x == 0), "{dc:?}");
    // Slots: cameras first, then the cascades, then the faces.
    let s = gpu.read(&seen);
    let n = CAMERAS + 4 * CAMERAS + 6 * LIGHTS;
    let expected: Vec<u32> = (0..n)
        .map(|i| match i {
            i if i < CAMERAS => 1,
            i if i < CAMERAS + 4 * CAMERAS => 2,
            _ => 3,
        })
        .collect();
    assert_eq!(&s[..n], &expected[..], "slots: {s:?}");
    assert!(s[n..].iter().all(|&k| k == 0), "slots: {s:?}");
}
