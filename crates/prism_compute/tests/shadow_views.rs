//! prism-aov.37: jobs sem `#[view]` (globais) nos estágios por view rodam **uma vez por frame**,
//! com várias câmeras e várias luzes pontuais com sombra (cada uma com 6 views auxiliares, que o
//! `camera_driver` roda antes das câmeras). Contagem com `atomicAdd` num slot por estágio. Um
//! kernel `#[view]` roda uma vez por câmera, nunca nas views auxiliares nem numa câmera com
//! `NoPrismViewJobs`.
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
