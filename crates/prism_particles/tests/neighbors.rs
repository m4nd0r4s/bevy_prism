//! The neighbours grid (`neighbors(radius = ..)`): every particle finds exactly the particles a
//! brute-force search finds within the radius, with their velocities, from a snapshot; the grid
//! wraps around, so particles far apart in the same bucket are never mixed up.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::prelude::*;
use prism_particles::types::{ParticleCore, ParticleLook};
use prism_test::{GpuTestContext, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    shader = "vfx/neighbors_probe.wesl",
    capacity = 512,
    integrate = false,
    neighbors(radius = 1.0, dim = 16)
)]
struct NeighborsProbe {
    #[param]
    radius: f32,
}

static CROWD: EmitterType = EmitterType::new("crowd");

const DT: f32 = 1.0 / 60.0;

fn lcg(s: &mut u32) -> f32 {
    *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*s >> 8) as f32 / (1u32 << 24) as f32
}

#[prism_test]
fn the_grid_finds_what_a_brute_force_search_finds(gpu: &mut GpuTestContext) {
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
        .add_particle_module::<NeighborsProbe>();
    gpu.set_frame_budget(3000);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<NeighborsProbe>>()
        .add(NeighborsProbe { radius: 1.0 });
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(&CROWD, Emitter::new(h).capacity(512).with_stats())
        .expect("define");
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(&CROWD).is_some()
    });
    // A warm-up emit makes the type run; then 400 particles: a dense cluster (so there are
    // plenty of neighbours), a long thin spread over 40 m (so the grid wraps), and negatives.
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .emit(&CROWD, Vec3::splat(100.0), Vec3::Y, 1, 0);
    gpu.update_until("the type to run", 1800, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get("crowd")
            .is_some_and(|t| t.dispatches > 0)
    });
    let mut s = 12345u32;
    let mut positions = Vec::new();
    for i in 0..400u32 {
        let p = if i < 250 {
            Vec3::new(
                lcg(&mut s) * 5.0,
                lcg(&mut s) * 3.0 - 1.5,
                lcg(&mut s) * 5.0 - 2.5,
            )
        } else {
            Vec3::new(
                lcg(&mut s) * 40.0 - 20.0,
                lcg(&mut s) * 2.0,
                lcg(&mut s) * 2.0,
            )
        };
        positions.push(p);
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .emit(&CROWD, p, Vec3::Y, 1, i % 7);
    }
    gpu.update_n(12);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = gpu
        .world()
        .resource::<ParticleTypes>()
        .buffers(&CROWD)
        .unwrap()
        .clone();
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let look: Vec<ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    let live: Vec<usize> = (0..core.len())
        .filter(|i| core[*i].life > 0.0 && core[*i].pos.x < 50.0)
        .collect();
    assert_eq!(live.len(), 400, "all the particles are alive");
    let mut total = 0.0f32;
    let mut mismatches = 0;
    for &i in &live {
        let (mut n, mut sum) = (0.0f32, 0.0f32);
        for &j in &live {
            if i != j && core[i].pos.distance_squared(core[j].pos) <= 1.0 {
                n += 1.0;
                sum += core[j].vel.x;
            }
        }
        total += n;
        let got = look[i].custom;
        if (got.x - n).abs() > 0.5 || (got.y - sum).abs() > 0.5 {
            mismatches += 1;
            if mismatches < 5 {
                println!(
                    "slot {i}: grid ({}, {}) brute force ({n}, {sum})",
                    got.x, got.y
                );
            }
        }
    }
    println!(
        "neighbours: {} particles, {:.1} neighbours each on average, {mismatches} mismatches",
        live.len(),
        total / live.len() as f32
    );
    assert!(
        total / live.len() as f32 > 2.0,
        "the test needs neighbours to find"
    );
    assert_eq!(mismatches, 0);
    assert_eq!(positions.len(), 400);
}
