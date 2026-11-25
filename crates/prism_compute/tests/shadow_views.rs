//! prism-aov.37: jobs sem `#[view]` (globais) nos estágios por view rodam **uma vez por frame**,
//! com várias câmeras e várias luzes pontuais com sombra (cada uma com 6 views auxiliares, que o
//! `camera_driver` roda antes das câmeras). Contagem com `atomicAdd` num slot por estágio. Um
//! kernel `#[view]` roda uma vez por câmera, nunca nas views auxiliares nem numa câmera com
//! `NoPrismViewJobs`.
//!
//! v0.3.2 (prism-aov.41): com `RunInShadowViews`, o mesmo job `#[view]` roda também em cada
//! cascata direcional das câmeras e em cada face das luzes pontuais, com o slot e o tipo da view
//! no `#[view(info)]`.
//!
//! Sem adapter de GPU (ou com `PRISM_SKIP_GPU=1`) imprime `SKIP` e passa.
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
/// Câmeras que rodam os jobs por view (mais uma com `NoPrismViewJobs`).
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
        // A primeira câmera (a que roda antes) fica sem jobs por view.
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

#[prism_test]
fn global_jobs_run_once_per_frame_with_point_light_shadows(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<CountSlot>();
    gpu.add_kernel::<CountView>();
    scene(gpu);
    let per_camera = gpu.buffer(vec![0u32; 1]);
    gpu.spawn((
        CountView {
            counter: per_camera.clone(),
            view: ViewBinding,
        },
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    let every = gpu.buffer(vec![0u32; GpuStage::ALL.len()]);
    let once = gpu.buffer(vec![0u32; GpuStage::ALL.len()]);
    for (i, stage) in GpuStage::ALL.into_iter().enumerate() {
        let slot = UVec4::new(i as u32, 0, 0, 0);
        gpu.spawn((
            CountSlot {
                counter: every.clone(),
                slot,
            },
            Dispatch::threads(1),
            stage,
            RunEvery::Frame,
            PipelinePolicy::BlockOnFirstUse,
        ));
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
    // O cenário tem mesmo views auxiliares (6 por luz pontual com sombra).
    let aux = auxiliary_views(gpu);
    println!("views auxiliares: {aux}; câmeras: {CAMERAS}");
    assert!(aux >= LIGHTS, "sem views auxiliares de sombra: {aux}");

    let a = gpu.read(&every);
    let va = gpu.read(&per_camera)[0];
    gpu.update_n(20);
    let b = gpu.read(&every);
    let vb = gpu.read(&per_camera)[0];
    let delta: Vec<u32> = a.iter().zip(&b).map(|(x, y)| y - x).collect();
    println!("execuções por estágio em {} frames: {delta:?}", delta[0]);
    assert!(delta[0] >= 20, "FrameStart não rodou todo frame: {delta:?}");
    for (stage, d) in GpuStage::ALL.into_iter().zip(&delta) {
        assert_eq!(*d, delta[0], "{stage:?} não rodou 1× por frame: {delta:?}");
    }
    // `#[view]`: uma vez por câmera com jobs por view, por frame. As duas leituras do contador
    // por câmera vêm um frame depois das do `every`: a razão é a mesma.
    println!("#[view]: {} execuções", vb - va);
    assert_eq!(
        vb - va,
        CAMERAS as u32 * delta[0],
        "#[view] não rodou 1× por câmera (sem as views auxiliares e a câmera excluída)"
    );
    let o = gpu.read(&once);
    println!("RunOnce por estágio: {o:?}");
    assert_eq!(
        o,
        vec![1u32; GpuStage::ALL.len()],
        "RunOnce por estágio: {o:?}"
    );
}

#[prism_test]
fn shadow_view_jobs_run_in_cascades_and_point_faces(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<CountKinds>();
    scene(gpu);
    // Uma luz direcional com 4 cascatas (por câmera).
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
    // (as leituras rodam frames a mais: compara as razões, no mesmo contador)
    let d: Vec<u32> = a.iter().zip(&b).map(|(x, y)| y - x).collect();
    let dc: Vec<u32> = c0.iter().zip(&c1).map(|(x, y)| y - x).collect();
    println!("execuções [câmera, cascata, face pontual, spot]: {d:?}");
    println!("sem RunInShadowViews: {dc:?}");
    // Por frame: 2 câmeras com jobs (a terceira tem `NoPrismViewJobs`), 4 cascatas de cada, 6
    // faces por luz pontual.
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
    // Slots: câmeras primeiro, depois as cascatas, depois as faces.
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
