//! 100k cubes animated by a kernel and drawn with `GpuInstances`: each instance's data
//! (position, scale, color) lives in a `GpuBuffer` written on the GPU every frame, with no round
//! trip through the CPU. The graph puts the kernel before the draw (`GpuInstances` is a consumer).
//!
//!   cargo run -p bevy_prism --example instances
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example instances   # exits and prints PASS
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;

const SIDE: u32 = 317; // 317² ≈ 100k
const N: u32 = SIDE * SIDE;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/instances.wesl")]
struct Wave {
    #[storage(write)]
    cubes: GpuBuffer<InstanceTransform>,
    #[storage(write)]
    probe: GpuBuffer<u32>,
    #[uniform]
    time: f32,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Wave>()
        .add_systems(Startup, setup)
        .add_systems(Update, (tick, report))
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut meshes: ResMut<Assets<Mesh>>) {
    let cubes = gpu.buffer_uninit::<InstanceTransform>(N as u64);
    let probe = gpu.buffer_uninit::<u32>(1);
    commands.spawn((
        Wave { cubes: cubes.clone(), probe: probe.clone(), time: 0.0 },
        Dispatch::per_element(&cubes),
    ));
    commands.spawn((Mesh3d(meshes.add(Cuboid::from_length(1.0))), GpuInstances::count(&cubes, N)));
    commands.spawn(CpuMirror::new(&probe));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 140.0, 260.0).looking_at(Vec3::new(0.0, -20.0, 0.0), Vec3::Y),
    ));
}

fn tick(time: Res<Time>, mut waves: Query<&mut Wave>) {
    waves.iter_mut().for_each(|mut w| w.time = time.elapsed_secs());
}

/// The height of cube 0, read from the GPU, must change over time (the kernel animates the
/// instances).
fn report(
    mirror: Single<&CpuMirror<u32>>,
    graph: Res<PrismGraph>,
    mut check: ResMut<ExampleCheck>,
    mut seen: Local<Vec<f32>>,
) {
    let Some(&[bits]) = mirror.latest() else { return };
    let h = f32::from_bits(bits);
    if seen.last() != Some(&h) {
        seen.push(h);
    }
    let ok = seen.len() >= 3 && !graph.has_errors();
    check.set(
        ok,
        format!("{N} instances; height of cube 0 = {h:.2} ({} distinct values)", seen.len()),
    );
}
