//! prism-aov.44 (Fase 4, leva 3): `RunInShadowViews` para `ComputeJob` (reflection).
//!
//! Um `ComputeJob` cujo shader declara recursos por view no `@group(1)` (`PrismViewInfo` e a
//! `View` do Bevy, reconhecidos pelo tipo) roda por view como um kernel tipado `#[view]`: com
//! `RunInShadowViews`, também em cada cascata direcional das câmeras e em cada face das luzes
//! pontuais. As execuções `[câmera, cascata, face pontual, spot]` têm de ser as mesmas do kernel
//! tipado `CountKinds` no mesmo cenário (`tests/shadow_views.rs`, v0.3.2), que roda junto como
//! referência. Controle: o mesmo `ComputeJob` sem `RunInShadowViews` roda só nas câmeras.
//!
//! Sem adapter de GPU (ou com `PRISM_SKIP_GPU=1`) imprime `SKIP` e passa.
//!
//!   cargo test -p prism_compute --test compute_job_shadow_views

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::load_kernel_asset;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

/// A referência tipada (a mesma do `shadow_views.rs`).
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
/// Câmeras que rodam os jobs por view (mais uma com `NoPrismViewJobs`).
const CAMERAS: usize = 2;

/// O cenário do `shadow_views.rs`: 3 luzes pontuais com sombra, 1 direcional (4 cascatas por
/// câmera), 2 câmeras com jobs e 1 com `NoPrismViewJobs`.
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

/// Contadores de um job: execuções por tipo de view e o tipo visto em cada slot.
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
    // Sem `GpuStage`: o escopo por view leva o job a um estágio por câmera.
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
    println!("tipado    [câmera, cascata, face pontual, spot]: {dt:?}");
    println!("ComputeJob [câmera, cascata, face pontual, spot]: {dd:?}");
    println!("ComputeJob sem RunInShadowViews: {dc:?}");
    // As leituras rodam frames a mais entre um contador e outro: compara as razões por frame.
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
        "ComputeJob ≠ kernel tipado: {dd:?} vs {dt:?}"
    );
    assert!(dc[0] > 0 && dc[1..].iter().all(|&x| x == 0), "{dc:?}");
    // Slots: câmeras primeiro, depois as cascatas, depois as faces; iguais aos do tipado.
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
    assert_eq!(sd, st, "slots do ComputeJob ≠ do tipado");
    let cams: Vec<u32> = (0..64).map(|i| u32::from(i < CAMERAS)).collect();
    assert_eq!(sc, cams, "sem RunInShadowViews: só os slots das câmeras");
}

/// Um `ComputeJob` com bindings por view num estágio global vira erro (como o `#[view]` tipado).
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
        panic!("esperava erro: {status:?}");
    };
    println!("erro: {msg}");
    assert!(msg.contains("estágio global"), "{msg}");
    assert_eq!(gpu.read(&c.counter), vec![0u32; 4]);
}
