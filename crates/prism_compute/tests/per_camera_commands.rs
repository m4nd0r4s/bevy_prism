//! `GpuCommands` dispatches run **once per frame** in the per-view stages (the first camera's
//! execution) unless they ask for `per_camera()`: then they run in every camera's execution, in
//! the same position of the stage's order, and not in a camera with `NoPrismViewJobs`.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP` and passes.
//!
//!   cargo test -p prism_compute --test per_camera_commands

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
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

/// Cameras that run per-view work (plus one with `NoPrismViewJobs`).
const CAMERAS: usize = 2;

fn cameras(gpu: &mut GpuTestContext) {
    let world = gpu.world_mut();
    let cube = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(1.0, 1.0, 1.0));
    let mat = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    world.spawn((Mesh3d(cube), MeshMaterial3d(mat), Transform::default()));
    for i in 0..=CAMERAS {
        let target = world
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                32,
                32,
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
            Transform::from_xyz(0.0, 2.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        if i == 0 {
            cam.insert(NoPrismViewJobs);
        }
    }
}

#[prism_test]
fn per_camera_commands_run_in_every_camera(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<CountSlot>();
    cameras(gpu);
    // [plain command, per_camera command, per_camera command in `FrameStart`].
    let counts = gpu.buffer(vec![0u32; 3]);
    let c = counts.clone();
    gpu.app().add_systems(Update, move |mut cmds: GpuCommands| {
        // Do not stack commands while the shaders compile.
        if cmds.pending() > 0 {
            return;
        }
        let k = |slot: u32| CountSlot {
            counter: c.clone(),
            slot: UVec4::new(slot, 0, 0, 0),
        };
        cmds.dispatch(k(0))
            .threads(1)
            .stage(GpuStage::AfterPrepass)
            .label("plain");
        cmds.dispatch(k(1))
            .threads(1)
            .stage(GpuStage::AfterPrepass)
            .per_camera()
            .label("per_camera");
        // A stage that runs once per frame: the flag changes nothing.
        cmds.dispatch(k(2))
            .threads(1)
            .stage(GpuStage::FrameStart)
            .per_camera()
            .label("frame_start");
    });
    gpu.update_n(30);
    let a = gpu.read(&counts);
    gpu.update_n(20);
    let b = gpu.read(&counts);
    let d: Vec<u32> = a.iter().zip(&b).map(|(x, y)| y - x).collect();
    println!("runs [plain, per_camera, FrameStart]: {d:?}");
    assert!(
        d[0] >= 15,
        "the plain command did not run every frame: {d:?}"
    );
    assert_eq!(
        d[1],
        CAMERAS as u32 * d[0],
        "per_camera: one run per camera with per-view work, none in the excluded one: {d:?}"
    );
    assert_eq!(d[2], d[0], "FrameStart is once per frame: {d:?}");
}
