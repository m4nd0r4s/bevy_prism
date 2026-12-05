//! Direct N-Body tiled: mesma física e mesmas condições iniciais da versão de referência,
//! mas reutilizando blocos de posições em memória `workgroup`.
//!
//! Cada thread calcula a aceleração de um corpo. O workgroup carrega blocos de 64 posições
//! uma única vez e todas as 64 threads reutilizam esse bloco antes de carregar o próximo.
//!
//!   cargo run -p bevy_prism --example n_body_tiled --release
//!
//! Esta versão mantém O(N²) interações; a otimização é de reutilização de memória, não algorítmica.
use bevy::prelude::*;
use bevy_prism::prelude::*;

const BODY_COUNT: u32 = 100_000;
const G: f32 = 1.0;
const SOFTENING: f32 = 0.5;
const DT: f32 = 1.0 / 60.0;
const TIME_SCALE: f32 = 2.0;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/n_body_tiled.wesl")]
struct NBodyTiledStep {
    #[storage(ping_pong)]
    positions: DoubleBuffer<Vec4>,

    #[storage(ping_pong)]
    velocities: DoubleBuffer<Vec4>,

    #[storage(write)]
    instances: GpuBuffer<InstanceTransform>,

    #[uniform]
    dt: f32,

    #[uniform]
    gravitational_constant: f32,

    #[uniform]
    softening: f32,

    #[uniform]
    body_count: u32,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_kernel::<NBodyTiledStep>()
        .add_systems(Startup, setup)
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut meshes: ResMut<Assets<Mesh>>) {
    let (initial_positions, initial_velocities) = create_initial_state();

    let positions = gpu.double_buffer(initial_positions);
    let velocities = gpu.double_buffer(initial_velocities);
    let instances = gpu.buffer_uninit::<InstanceTransform>(BODY_COUNT as u64);

    let dispatch = Dispatch::per_element(&instances);

    let sequence = ComputeSequence::new("n_body_tiled")
        .step(
            NBodyTiledStep {
                positions: positions.clone(),
                velocities: velocities.clone(),
                instances: instances.clone(),
                dt: DT * TIME_SCALE,
                gravitational_constant: G,
                softening: SOFTENING,
                body_count: BODY_COUNT,
            },
            dispatch,
        )
        .swap(&positions)
        .swap(&velocities);

    commands.spawn((sequence, RunEvery::Frame));

    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.5).mesh().uv(12, 8))),
        GpuInstances::count(&instances, BODY_COUNT),
    ));

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 100.0, 130.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    commands.spawn((
        PointLight { intensity: 5_000_000.0, range: 300.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(0.0, 80.0, 0.0),
    ));
}

/// Mantida idêntica à versão Direct para permitir uma comparação justa.
fn create_initial_state() -> (Vec<Vec4>, Vec<Vec4>) {
    let mut positions = Vec::with_capacity(BODY_COUNT as usize);
    let mut velocities = Vec::with_capacity(BODY_COUNT as usize);

    positions.push(Vec4::new(0.0, 0.0, 0.0, 500.0));
    velocities.push(Vec4::ZERO);

    for i in 1..BODY_COUNT {
        let t = i as f32 / (BODY_COUNT - 1) as f32;
        let angle = i as f32 * 2.39996323;
        let radius = 8.0 + t * 65.0;
        let mass = 0.3 + (i % 7) as f32 * 0.12;

        let x = radius * angle.cos();
        let z = radius * angle.sin();
        let speed = (G * 500.0 / radius).sqrt();

        let vx = -angle.sin() * speed;
        let vz = angle.cos() * speed;

        positions.push(Vec4::new(x, 0.0, z, mass));
        velocities.push(Vec4::new(vx, 0.0, vz, 0.0));
    }

    (positions, velocities)
}
