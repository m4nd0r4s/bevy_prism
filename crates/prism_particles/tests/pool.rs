//! The pool on its own: `prism_particles` without `prism_vfx`. A test system plays the owner (it
//! creates a pool with `create_pool` and queues one `StepSpec` per frame with `queue_step`), the
//! way `ParticleEffect` does, and the particles fall under the module's gravity with the
//! semi-implicit Euler the simulation uses (`vel += g dt`, then `pos += vel dt`), exactly.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_gpu::prelude::*;
use prism_particles::prelude::*;
use prism_particles::types::ParticleCore;
use prism_particles::{ParticleJobs, ParticleRecipes, ParticleSystems, PoolSpec, StepSpec};
use prism_test::{GpuTestContext, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/falling.wesl", capacity = 256)]
struct Falling {
    #[param]
    gravity: f32,
}

const DT: f32 = 1.0 / 60.0;
const G: f32 = 9.8;
const BURST: u32 = 100;

#[derive(Resource)]
struct Pool {
    buffers: ParticleBuffers,
    module: Handle<Falling>,
}

fn create(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut modules: ResMut<Assets<Falling>>,
) {
    let spec = PoolSpec {
        name: "falling",
        sort: ParticleSort::None,
        collision: ParticleCollision::default(),
        render: None,
    };
    let (buffers, _owned) =
        prism_particles::create_pool::<Falling>(&mut commands, &mut gpu, &mut meshes, &spec);
    commands.insert_resource(Pool {
        buffers,
        module: modules.add(Falling { gravity: G }),
    });
}

/// One step per frame: the burst on the first one.
fn step(
    time: Res<Time>,
    pool: Option<Res<Pool>>,
    modules: Res<Assets<Falling>>,
    mut recipes: ResMut<ParticleRecipes>,
    mut jobs: ParticleJobs,
    mut frame: Local<u32>,
) {
    let (Some(pool), true) = (pool, time.delta_secs() > 0.0) else {
        return;
    };
    let Some(module) = modules.get(&pool.module) else {
        return;
    };
    *frame += 1;
    let spec = StepSpec {
        spawn_n: if *frame == 1 { BURST } else { 0 },
        dt: time.delta_secs(),
        time: time.elapsed_secs(),
        frame: *frame,
        seed: 1,
        world_from_local: Mat4::from_translation(Vec3::new(0.0, 10.0, 0.0)),
        collision: ParticleCollision::default(),
        stats: false,
    };
    prism_particles::queue_step::<Falling>(
        &mut recipes,
        &pool.buffers,
        prism_particles::ParticleModule::params(module),
        &spec,
        None,
        &mut jobs,
    );
}

#[prism_test]
fn the_pool_runs_without_prism_vfx(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            PrismParticlesPlugin,
        ))
        .add_particle_module::<Falling>()
        .add_systems(Startup, create)
        .add_systems(PreUpdate, step.in_set(ParticleSystems::Prepare));
    gpu.set_frame_budget(2000);
    gpu.update_until("the pool", 1200, |w: &mut World| {
        w.contains_resource::<Pool>()
    });
    let particles = gpu.world().resource::<Pool>().buffers.particles().clone();
    // Run until the burst is alive and has fallen for a while, then freeze time and read.
    gpu.update_n(45);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let core: Vec<ParticleCore> = gpu.read(&particles);
    let alive: Vec<&ParticleCore> = core.iter().filter(|p| p.life > 0.0).collect();
    assert_eq!(alive.len(), BURST as usize, "the burst is alive");
    // Every particle aged the same number of whole steps (spawned in the first step).
    let age = alive[0].age;
    let n = (age / DT).round();
    assert!(n > 10.0, "{n} steps");
    let (mut worst_v, mut worst_y) = (0.0f32, 0.0f32);
    for p in &alive {
        assert!((p.age - age).abs() < 1e-5, "same age");
        // n steps of: vel -= g dt; pos += vel dt.
        let vel = -G * DT * n;
        let y = 10.0 - G * DT * DT * n * (n + 1.0) / 2.0;
        worst_v = worst_v.max((p.vel.y - vel).abs());
        worst_y = worst_y.max((p.pos.y - y).abs());
        assert_eq!((p.pos.x, p.pos.z), (0.0, 0.0));
    }
    println!("pool: {n} steps; velocity error {worst_v:e}, position error {worst_y:e}");
    assert!(worst_v < 1e-3 && worst_y < 1e-3, "{worst_v}, {worst_y}");
}
