//! `#[mesh_sampler]` and the generated `surface(seed)` function (prism-9g0.11): particles spawn on
//! the surface of the module's mesh, uniformly **by area**, with the face normal as their
//! direction. A 1 x 1 x 4 box has 2 m² of end caps and 16 m² of sides: 1/9 of the particles must
//! land on the caps.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::prelude::*;
use prism_particles::types::ParticleCore;
use prism_particles::{InstanceInput, Spawn};
use prism_test::{GpuTestContext, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/shards.wesl", capacity = 4096, integrate = false)]
struct Shards {
    #[param]
    speed: f32,
    #[mesh_sampler]
    surface: Handle<Mesh>,
}

static SHARDS: EmitterType = EmitterType::new("shards");
const DT: f32 = 1.0 / 60.0;
const N: usize = 4000;

#[prism_test]
fn particles_spawn_on_the_surface_by_area(gpu: &mut GpuTestContext) {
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
        .add_particle_module::<Shards>();
    gpu.set_frame_budget(3000);
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(1.0, 1.0, 4.0));
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<Shards>>()
        .add(Shards {
            speed: 2.0,
            surface: mesh,
        });
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(
            &SHARDS,
            Emitter::new(module)
                .capacity(4096)
                .spawn(Spawn::burst(N as u32)),
        )
        .expect("define");
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(&SHARDS).is_some()
    });
    let origin = Vec3::new(10.0, 0.0, 0.0);
    let (id, buffers) = {
        let mut t = gpu.world_mut().resource_mut::<ParticleTypes>();
        let inp = InstanceInput {
            world_from_local: Mat4::from_translation(origin),
            ..default()
        };
        let id = t.start(&SHARDS, inp).expect("start");
        (id, t.buffers(&SHARDS).unwrap().clone())
    };
    gpu.update_until("the type to run", 1800, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get("shards")
            .is_some_and(|t| t.dispatches > 0)
    });
    let mut time = 0.0f32;
    for _ in 0..8 {
        time += DT;
        gpu.world_mut().resource_mut::<ParticleTypes>().set_input(
            id,
            InstanceInput {
                world_from_local: Mat4::from_translation(origin),
                time,
                dt: DT,
                ..default()
            },
        );
        gpu.update();
    }
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(6);
    let core: Vec<ParticleCore> = gpu.read(buffers.particles());
    let alive: Vec<&ParticleCore> = core.iter().filter(|p| p.life > 0.0).collect();
    assert_eq!(alive.len(), N, "the burst is alive");
    let (mut off_surface, mut wrong_normal, mut caps) = (0, 0, 0);
    for p in &alive {
        let q = p.pos - origin;
        // On the surface of the box (half extents 0.5, 0.5, 2) within float noise.
        let on = [
            ((q.x.abs() - 0.5).abs(), Vec3::X * q.x.signum()),
            ((q.y.abs() - 0.5).abs(), Vec3::Y * q.y.signum()),
            ((q.z.abs() - 2.0).abs(), Vec3::Z * q.z.signum()),
        ];
        let inside = q.x.abs() <= 0.5 + 1e-4 && q.y.abs() <= 0.5 + 1e-4 && q.z.abs() <= 2.0 + 1e-4;
        let Some((_, normal)) = on.iter().min_by(|a, b| a.0.total_cmp(&b.0)).copied() else {
            continue;
        };
        if !inside || on.iter().all(|(d, _)| *d > 1e-4) {
            off_surface += 1;
            continue;
        }
        // The direction is the face's normal (speed 2).
        if (p.vel / 2.0 - normal).length() > 1e-3 {
            wrong_normal += 1;
        }
        caps += usize::from((q.z.abs() - 2.0).abs() < 1e-4);
    }
    let caps_share = caps as f32 / N as f32;
    println!(
        "mesh surface: {N} particles, {off_surface} off the surface, {wrong_normal} with the \
         wrong normal, {:.1}% on the end caps (1/9 = 11.1% by area)",
        caps_share * 100.0
    );
    assert_eq!(off_surface, 0);
    assert_eq!(wrong_normal, 0);
    assert!(
        (caps_share - 1.0 / 9.0).abs() < 0.025,
        "uniform by area: {caps_share}"
    );
    // And uniform inside a face: the points of the +X side (a 1 x 4 face) cover z evenly.
    let side: Vec<f32> = alive
        .iter()
        .map(|p| p.pos - origin)
        .filter(|q| (q.x - 0.5).abs() < 1e-4)
        .map(|q| q.z)
        .collect();
    let mean = side.iter().sum::<f32>() / side.len() as f32;
    let spread = (side.iter().map(|z| (z - mean).powi(2)).sum::<f32>() / side.len() as f32).sqrt();
    // A uniform coordinate over 4 m has sigma = 4 / sqrt(12) = 1.155.
    assert!(
        mean.abs() < 0.15 && (spread - 1.155).abs() < 0.12,
        "mean {mean}, sigma {spread}"
    );
}
