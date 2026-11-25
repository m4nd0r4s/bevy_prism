//! 100 mil cubos animados por um kernel e desenhados com `GpuInstances`: os dados de cada
//! instância (posição, escala, cor) ficam num `GpuBuffer` escrito na GPU todo frame, sem ida e
//! volta pela CPU. O grafo põe o kernel antes do desenho (o `GpuInstances` é um consumidor).
//!
//!   cargo run -p bevy_prism --example instances
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example instances   # sai e imprime PASS
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;

const SIDE: u32 = 317; // 317² ≈ 100 mil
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

/// A altura do cubo 0, lida da GPU, tem de mudar com o tempo (o kernel anima as instâncias).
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
        format!("{N} instâncias; altura do cubo 0 = {h:.2} ({} valores distintos)", seen.len()),
    );
}
