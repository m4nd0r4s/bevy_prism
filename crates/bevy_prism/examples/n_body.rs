use bevy::prelude::*;
use bevy_prism::prelude::*;

const BODY_COUNT: u32 = 50000;
const G: f32 = 1.0;
const SOFTENING: f32 = 0.5;
const DT: f32 = 1.0 / 60.0;
const TIME_SCALE: f32 = 2.0;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/n_body.wesl")]
struct NBodyStep {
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

#[derive(Resource)]
struct Simulation {
    sequence: Entity,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_kernel::<NBodyStep>()
        .add_systems(Startup, setup)
        .add_systems(Update, update_simulation)
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut meshes: ResMut<Assets<Mesh>>) {
    let (initial_positions, initial_velocities) = create_initial_state();

    let positions = gpu.double_buffer(initial_positions);
    let velocities = gpu.double_buffer(initial_velocities);

    let instances = gpu.buffer_uninit::<InstanceTransform>(BODY_COUNT as u64);

    let dispatch = Dispatch::per_element(&instances);

    let sequence = ComputeSequence::new("n_body")
        .step(
            NBodyStep {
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

    let sequence_entity = commands.spawn((sequence, RunEvery::Frame)).id();

    commands.insert_resource(Simulation { sequence: sequence_entity });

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

fn create_initial_state() -> (Vec<Vec4>, Vec<Vec4>) {
    let mut positions = Vec::with_capacity(BODY_COUNT as usize);
    let mut velocities = Vec::with_capacity(BODY_COUNT as usize);

    // Corpo central: massa elevada.
    positions.push(Vec4::new(0.0, 0.0, 0.0, 500.0));
    velocities.push(Vec4::ZERO);

    // Distribuição determinística dos corpos em órbitas.
    for i in 1..BODY_COUNT {
        let t = i as f32 / (BODY_COUNT - 1) as f32;

        let angle = i as f32 * 2.39996323;
        let radius = 8.0 + t * 65.0;

        let mass = 0.3 + (i % 7) as f32 * 0.12;

        let x = radius * angle.cos();
        let z = radius * angle.sin();

        // Velocidade orbital aproximada.
        let speed = (G * 500.0 / radius).sqrt();

        let vx = -angle.sin() * speed;
        let vz = angle.cos() * speed;

        positions.push(Vec4::new(x, 0.0, z, mass));
        velocities.push(Vec4::new(vx, 0.0, vz, 0.0));
    }

    (positions, velocities)
}

fn update_simulation(time: Res<Time>, mut query: Query<&mut NBodyStep>) {
    // O estado é mantido na GPU. A sequência executa um passo por frame.
    // Este sistema pode ser utilizado futuramente para atualizar parâmetros.
    let _ = time.delta_secs();

    for mut step in &mut query {
        step.dt = DT * TIME_SCALE;
    }
}

