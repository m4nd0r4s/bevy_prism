//! `ParticleSim` (headless particle harness): the documented use, on a small module.
//!
//! - a burst rises at the module's speed and dies after its life, step for step;
//! - the same seed and the same steps give bit-identical particles (as a set: the slot order is
//!   not stable), another seed does not;
//! - a rate spawns what rate times time says, and the sim's stats agree with the readback.

use bevy::prelude::*;
use prism_particles::prelude::*;
use prism_particles::{Spawn, StdParticle};
use prism_test::{GpuTestContext, ParticleSim, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/sim_rise.wesl", capacity = 1024)]
struct SimRise {
    #[param]
    rise: f32,
    #[param]
    life: f32,
}

fn module() -> SimRise {
    SimRise {
        rise: 2.0,
        life: 1.0,
    }
}

#[prism_test]
fn a_burst_rises_and_dies(gpu: &mut GpuTestContext) {
    let mut sim = ParticleSim::new(gpu, module())
        .seed(42)
        .spawn(Spawn::burst(500))
        .max_lifetime(1.0);
    sim.run_seconds(0.5);
    let ps: Vec<StdParticle> = sim.read();
    assert_eq!(ps.len(), 500, "the burst is alive after half a second");
    for p in &ps {
        assert!((p.vel.y - 2.0).abs() < 1e-6, "vel {:?}", p.vel);
        // Position follows age: `pos.y = rise * age` (the semi-implicit step the simulation uses).
        assert!(
            (p.pos.y - 2.0 * p.age).abs() < 1e-3,
            "y {} after {} s",
            p.pos.y,
            p.age
        );
        assert!(p.age > 0.4 && p.age < 0.52, "age {}", p.age);
    }
    sim.run_seconds(1.0);
    let stats = sim.stats();
    assert_eq!(stats.alive, 0, "all dead after a second and a half");
    assert_eq!(stats.spawned, 500);
    assert_eq!(stats.steps, 90);
    println!(
        "ParticleSim: 500 particles rose and died in {} steps",
        stats.steps
    );
}

/// One run in a context of its own (a context holds the GPU lock, so they are made in turn).
fn run(seed: u32) -> Option<Vec<(f32, f32, f32)>> {
    let mut gpu = GpuTestContext::new()?;
    let mut sim = ParticleSim::new(&mut gpu, module())
        .seed(seed)
        .spawn(Spawn::burst(64));
    sim.run_seconds(0.25);
    let mut particles: Vec<(f32, f32, f32)> = sim
        .read()
        .iter()
        .map(|p| (p.vel.x, p.pos.x, p.pos.y))
        .collect();
    // The set is deterministic; the slot a particle lands in is not (the free list is an atomic
    // stack), so compare in a canonical order.
    particles.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    Some(particles)
}

#[test]
fn the_same_seed_gives_the_same_particles() {
    let (Some(a), Some(b), Some(c)) = (run(7), run(7), run(8)) else {
        println!("SKIP: no GPU adapter");
        return;
    };
    assert_eq!(a.len(), 64);
    assert_eq!(a, b, "the same seed and steps: bit-identical particles");
    assert_ne!(a, c, "another seed: other particles");
}

#[prism_test]
fn a_rate_spawns_rate_times_time(gpu: &mut GpuTestContext) {
    let mut sim = ParticleSim::new(gpu, module())
        .seed(1)
        .spawn(Spawn::rate(120.0));
    sim.run_seconds(2.0);
    let stats = sim.stats();
    // 120 per second for 2 s, minus what already died (life 1 s) = about 120 alive.
    assert!(
        (235..=245).contains(&(stats.spawned as i64)),
        "{} spawned",
        stats.spawned
    );
    assert!(
        (110..=125).contains(&(stats.alive as i64)),
        "{} alive",
        stats.alive
    );
    let read = sim.read().len() as u32;
    assert_eq!(read, stats.alive, "stats and read agree");
}

/// `read_canonical` needs no sorting of your own: the order is by value, not by slot.
fn run_canonical(seed: u32) -> Option<String> {
    let mut gpu = GpuTestContext::new()?;
    let mut sim = ParticleSim::new(&mut gpu, module())
        .seed(seed)
        .spawn(Spawn::burst(64));
    sim.run_seconds(0.25);
    Some(format!("{:?}", sim.read_canonical()))
}

#[test]
fn read_canonical_is_slot_order_independent() {
    let (Some(a), Some(b), Some(c)) = (run_canonical(7), run_canonical(7), run_canonical(8)) else {
        println!("SKIP: no GPU adapter");
        return;
    };
    assert_eq!(
        a, b,
        "the same seed and steps: the same list, in the same order"
    );
    assert_ne!(a, c);
}
