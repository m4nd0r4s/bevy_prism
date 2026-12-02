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

/// The same probe on a 2D grid (X and Z select the cell; Y does not).
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    shader = "vfx/neighbors_probe.wesl",
    name = "neighbors_probe",
    capacity = 512,
    integrate = false,
    neighbors(radius = 1.0, dim = 16, plane = xz)
)]
struct FlatProbe {
    #[param]
    radius: f32,
}

/// Walks its neighbours and checks the order inside each cell.
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    shader = "vfx/neighbors_order.wesl",
    name = "neighbors_order",
    capacity = 512,
    integrate = false,
    neighbors(radius = 1.0, dim = 16)
)]
struct OrderProbe {
    #[param]
    radius: f32,
}

/// Counts its neighbours from an `on_collide` hook.
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    shader = "vfx/neighbors_hook.wesl",
    name = "neighbors_hook",
    capacity = 64,
    collide = Colliders,
    on_collide,
    neighbors(radius = 1.0, dim = 16)
)]
struct HookProbe {
    #[param]
    radius: f32,
}

static CROWD: EmitterType = EmitterType::new("crowd");
static FLAT: EmitterType = EmitterType::new("flat");
static ORDER: EmitterType = EmitterType::new("order");
static ORDER_REV: EmitterType = EmitterType::new("order_rev");
static HOOK: EmitterType = EmitterType::new("hook");

const DT: f32 = 1.0 / 60.0;

fn lcg(s: &mut u32) -> f32 {
    *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*s >> 8) as f32 / (1u32 << 24) as f32
}

/// 400 particles (a dense cluster, a thin spread over 40 m so the grid wraps, and a quarter of them
/// at heights `y_spread` apart) against a brute-force search with the same radius.
fn crowd<M: ParticleModule>(
    gpu: &mut GpuTestContext,
    module: M,
    ty: &'static EmitterType,
    name: &'static str,
    y_spread: f32,
) {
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
        .add_particle_module::<M>();
    gpu.set_frame_budget(3000);
    let h = gpu.world_mut().resource_mut::<Assets<M>>().add(module);
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(ty, Emitter::new(h).capacity(512).with_stats())
        .expect("define");
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(ty).is_some()
    });
    // A warm-up emit makes the type run; then 400 particles: a dense cluster (so there are
    // plenty of neighbours), a long thin spread over 40 m (so the grid wraps), and negatives.
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .emit(ty, Vec3::splat(100.0), Vec3::Y, 1, 0);
    gpu.update_until("the type to run", 1800, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get(name)
            .is_some_and(|t| t.dispatches > 0)
    });
    let mut s = 12345u32;
    let mut positions = Vec::new();
    for i in 0..400u32 {
        let p = if i < 250 {
            Vec3::new(
                lcg(&mut s) * 5.0,
                lcg(&mut s) * 3.0 - 1.5 + (lcg(&mut s) - 0.5) * y_spread,
                lcg(&mut s) * 5.0 - 2.5,
            )
        } else {
            Vec3::new(
                lcg(&mut s) * 40.0 - 20.0,
                lcg(&mut s) * 2.0 + (lcg(&mut s) - 0.5) * y_spread,
                lcg(&mut s) * 2.0,
            )
        };
        positions.push(p);
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .emit(ty, p, Vec3::Y, 1, i % 7);
    }
    gpu.update_n(12);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = gpu
        .world()
        .resource::<ParticleTypes>()
        .buffers(ty)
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

#[prism_test]
fn the_grid_finds_what_a_brute_force_search_finds(gpu: &mut GpuTestContext) {
    crowd(gpu, NeighborsProbe { radius: 1.0 }, &CROWD, "crowd", 0.0);
}

/// A 2D grid (X and Z choose the cell, Y does not) finds the same neighbours, with the heights
/// of the particles up to 6 m apart (the distance still counts Y).
#[prism_test]
fn a_2d_grid_finds_the_same_neighbours(gpu: &mut GpuTestContext) {
    crowd(gpu, FlatProbe { radius: 1.0 }, &FLAT, "flat", 6.0);
}

/// Walks the grid in a deterministic order with `Emitter::ordered_neighbors`: inside every cell the
/// neighbours come in the order of their state (position, then velocity), and a sum of floats over
/// them, which depends on the order, is the same to the last bit for two types whose particles
/// landed in different slots (the second type is emitted in the reverse order): the order must not
/// depend on the slots.
#[prism_test]
fn ordered_neighbors_come_in_a_fixed_order_whatever_the_slots(gpu: &mut GpuTestContext) {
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
        .add_particle_module::<OrderProbe>();
    gpu.set_frame_budget(3000);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<OrderProbe>>()
        .add(OrderProbe { radius: 1.0 });
    for ty in [&ORDER, &ORDER_REV] {
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .define(
                ty,
                Emitter::new(h.clone())
                    .capacity(512)
                    .ordered_neighbors()
                    .with_stats(),
            )
            .expect("define");
    }
    gpu.update_until("the arenas", 1200, |w: &mut World| {
        let t = w.resource::<ParticleTypes>();
        t.buffers(&ORDER).is_some() && t.buffers(&ORDER_REV).is_some()
    });
    for ty in [&ORDER, &ORDER_REV] {
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .emit(ty, Vec3::splat(100.0), Vec3::Y, 1, 0);
    }
    gpu.update_until("the types to run", 1800, |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        ["order", "order_rev"]
            .iter()
            .all(|n| d.get(n).is_some_and(|t| t.dispatches > 0))
    });
    // 400 particles in a dense cluster, several to a cell.
    let mut s = 777u32;
    let points: Vec<Vec3> = (0..400)
        .map(|_| Vec3::new(lcg(&mut s) * 3.0, lcg(&mut s) * 3.0, lcg(&mut s) * 3.0))
        .collect();
    for p in &points {
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .emit(&ORDER, *p, Vec3::Y, 1, 0);
    }
    for p in points.iter().rev() {
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .emit(&ORDER_REV, *p, Vec3::Y, 1, 0);
    }
    gpu.update_n(12);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let read = |gpu: &mut GpuTestContext, ty: &EmitterType| -> Vec<([u32; 3], Vec4)> {
        let b = gpu
            .world()
            .resource::<ParticleTypes>()
            .buffers(ty)
            .unwrap()
            .clone();
        let core: Vec<ParticleCore> = gpu.read(b.particles());
        let look: Vec<ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
        // By position (unique), so the two types compare whatever slots the particles got.
        let mut out: Vec<([u32; 3], Vec4)> = (0..core.len())
            .filter(|i| core[*i].life > 0.0 && core[*i].pos.x < 50.0)
            .map(|i| {
                let p = core[i].pos;
                (
                    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()],
                    look[i].custom,
                )
            })
            .collect();
        out.sort_by_key(|(k, _)| *k);
        out
    };
    let (a, b) = (read(gpu, &ORDER), read(gpu, &ORDER_REV));
    assert_eq!((a.len(), b.len()), (400, 400));
    let seen: f32 = a.iter().map(|(_, v)| v.x).sum();
    let bad: f32 = a.iter().chain(&b).map(|(_, v)| v.y).sum();
    assert!(seen > 400.0 * 5.0, "the cluster has neighbours: {seen}");
    assert_eq!(bad, 0.0, "pairs out of order inside a cell");
    println!("ordered walk: {seen} neighbours seen, 0 out of order; both orders of emission agree");
    assert_eq!(a, b, "the sums depend on the slots");
}

/// A hook can walk the grid too: the particles of a cluster that hit a plane in the same frame
/// each find the other 19 from `on_collide`.
#[prism_test]
fn a_hook_can_walk_the_neighbours_grid(gpu: &mut GpuTestContext) {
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
        .add_particle_module::<HookProbe>();
    gpu.set_frame_budget(3000);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<HookProbe>>()
        .add(HookProbe { radius: 1.0 });
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(&HOOK, Emitter::new(h).capacity(64))
        .expect("define");
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(&HOOK).is_some()
    });
    gpu.world_mut().resource_mut::<ParticleTypes>().emit(
        &HOOK,
        Vec3::new(50.0, 40.0, 0.0),
        Vec3::Y,
        1,
        0,
    );
    gpu.update_until("the type to run", 1800, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get("hook")
            .is_some_and(|t| t.dispatches > 0)
    });
    // 20 particles at 0.5 m, falling at 10 m/s: they reach the plane in the same frame.
    gpu.world_mut().resource_mut::<ParticleTypes>().emit(
        &HOOK,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::Y,
        20,
        0,
    );
    gpu.update_n(30);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = gpu
        .world()
        .resource::<ParticleTypes>()
        .buffers(&HOOK)
        .unwrap()
        .clone();
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let look: Vec<ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    let cluster: Vec<usize> = (0..core.len())
        .filter(|i| core[*i].life > 0.0 && core[*i].pos.x < 10.0)
        .collect();
    assert_eq!(cluster.len(), 20);
    let counts: Vec<f32> = cluster.iter().map(|i| look[*i].custom.x).collect();
    println!("neighbours seen from the hook: {counts:?}");
    assert!(counts.iter().all(|c| *c == 19.0), "{counts:?}");
}
