//! The arena on its own: `prism_particles` without `prism_vfx`. The test plays the owner of the
//! instances (it defines an emitter type, starts instances, feeds them their frame and emits),
//! the way `VfxPlayer` does, and checks what lands in the arena:
//!
//! - particles fall under the module's gravity with the semi-implicit Euler the simulation uses,
//!   exactly (the V1 pool test, on the arena);
//! - 24 instances with different transforms and parameters share one hot buffer, one cold buffer
//!   and one dispatch per stage: the dispatch count does not change with the instance count;
//! - `emit` records land where they were emitted, with their normal and user value, and cost no
//!   instance;
//! - a full type refuses (`Skip`) or steals (`Steal`) and is reported as saturated;
//! - `Spawn::per_meter` lays particles along the instance's motion.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::prelude::*;
use prism_particles::types::{ParticleCore, ParticleLook};
use prism_particles::{InstanceId, InstanceInput, Spawn, StartError};
use prism_test::{GpuTestContext, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/falling.wesl", capacity = 256)]
struct Falling {
    #[param]
    gravity: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/probe.wesl", capacity = 64)]
struct Probe {
    #[param]
    life: f32,
}

static FALLING: EmitterType = EmitterType::new("falling");
static SPARKS: EmitterType = EmitterType::new("sparks");
static IMPACTS: EmitterType = EmitterType::new("impacts");
static SMALL_SKIP: EmitterType = EmitterType::new("small_skip");
static SMALL_STEAL: EmitterType = EmitterType::new("small_steal");
static TRAIL: EmitterType = EmitterType::new("trail");

const DT: f32 = 1.0 / 60.0;
const G: f32 = 9.8;

fn setup(gpu: &mut GpuTestContext) {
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
        .add_particle_module::<Probe>();
    gpu.set_frame_budget(3000);
}

fn probe(gpu: &mut GpuTestContext, life: f32) -> Handle<Probe> {
    gpu.world_mut()
        .resource_mut::<Assets<Probe>>()
        .add(Probe { life })
}

fn define(gpu: &mut GpuTestContext, ty: &EmitterType, emitter: Emitter) {
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(ty, emitter)
        .expect("define");
}

fn types(gpu: &mut GpuTestContext) -> Mut<'_, ParticleTypes> {
    gpu.world_mut().resource_mut::<ParticleTypes>()
}

fn input(pos: Vec3, time: f32) -> InstanceInput {
    InstanceInput {
        world_from_local: Mat4::from_translation(pos),
        time,
        dt: DT,
        ..default()
    }
}

/// Waits until the type's arena has its GPU buffers (the shaders may still be compiling).
fn arena_ready(gpu: &mut GpuTestContext, ty: &EmitterType) {
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(ty).is_some()
    });
}

/// Waits until the type has recorded its first dispatches: the shaders are compiled, so from here
/// on every frame the test feeds is a frame the arena processes. Needs a started instance (or an
/// emit): a type with nothing alive records nothing.
fn running(gpu: &mut GpuTestContext, name: &str) {
    gpu.update_until("the type to run", 1800, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get(name)
            .is_some_and(|t| t.dispatches > 0)
    });
}

#[prism_test]
fn the_arena_runs_without_prism_vfx(gpu: &mut GpuTestContext) {
    setup(gpu);
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<Falling>>()
        .add(Falling { gravity: G });
    define(gpu, &FALLING, Emitter::new(module).capacity(256));
    arena_ready(gpu, &FALLING);
    let (id, buffers) = {
        let mut t = types(gpu);
        let inp = input(Vec3::new(0.0, 10.0, 0.0), 0.0);
        let id = t.start(&FALLING, inp).expect("start");
        (id, t.buffers(&FALLING).unwrap().clone())
    };
    running(gpu, "falling");
    let mut time = 0.0f32;
    // 45 steps, then freeze: the burst of the first frame has fallen for a while.
    for k in 0..45 {
        time += DT;
        let mut inp = input(Vec3::new(0.0, 10.0, 0.0), time);
        inp.extra_spawns = if k == 0 { 100 } else { 0 };
        types(gpu).set_input(id, inp);
        gpu.update();
    }
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let core: Vec<ParticleCore> = gpu.read(buffers.particles());
    let alive: Vec<&ParticleCore> = core.iter().filter(|p| p.life > 0.0).collect();
    assert_eq!(alive.len(), 100, "the burst is alive");
    let age = alive[0].age;
    let n = (age / DT).round();
    assert!(n > 10.0, "{n} steps");
    let (mut worst_v, mut worst_y) = (0.0f32, 0.0f32);
    for p in &alive {
        assert!((p.age - age).abs() < 1e-5, "same age");
        let vel = -G * DT * n;
        let y = 10.0 - G * DT * DT * n * (n + 1.0) / 2.0;
        worst_v = worst_v.max((p.vel.y - vel).abs());
        worst_y = worst_y.max((p.pos.y - y).abs());
        assert_eq!((p.pos.x, p.pos.z), (0.0, 0.0));
    }
    println!("arena: {n} steps; velocity error {worst_v:e}, position error {worst_y:e}");
    assert!(worst_v < 1e-3 && worst_y < 1e-3, "{worst_v}, {worst_y}");
}

/// Dispatches the type recorded in the last frame.
fn dispatches(gpu: &GpuTestContext, name: &str) -> u32 {
    gpu.world()
        .resource::<ParticleDiagnostics>()
        .get(name)
        .map_or(0, |t| t.dispatches)
}

#[prism_test]
fn instances_share_one_set_of_dispatches(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 1000.0);
    define(
        gpu,
        &SPARKS,
        Emitter::new(h).capacity(64).budget(64 * 32).with_stats(),
    );
    arena_ready(gpu, &SPARKS);
    // One instance first: the dispatch count of a frame that spawns and of one that does not.
    let (one_spawn, one_idle) = {
        let id = types(gpu).start(&SPARKS, input(Vec3::ZERO, DT)).unwrap();
        running(gpu, "sparks");
        let mut t = DT;
        let mut spawn = 0;
        let mut idle = 0;
        for k in 0..12 {
            t += DT;
            let mut inp = input(Vec3::ZERO, t);
            inp.extra_spawns = u32::from(k % 2 == 0) * 2;
            types(gpu).set_input(id, inp);
            gpu.update();
            if k % 2 == 0 {
                spawn = dispatches(gpu, "sparks");
            } else {
                idle = dispatches(gpu, "sparks");
            }
        }
        types(gpu).release(id);
        gpu.update_n(4);
        (spawn, idle)
    };
    assert!(
        one_idle > 0 && one_spawn > one_idle,
        "{one_spawn} {one_idle}"
    );
    // 24 instances: different positions and parameters, same dispatches.
    let ids: Vec<InstanceId> = (0..24)
        .map(|i| {
            let mut inp = input(Vec3::new(i as f32 * 2.0, 0.0, 0.0), DT);
            inp.params[0] = Vec4::new(i as f32 + 0.5, 0.0, 0.0, 0.0);
            inp.user = 100 + i;
            types(gpu).start(&SPARKS, inp).expect("a slice")
        })
        .collect();
    let mut t = DT;
    let (mut many_spawn, mut many_idle) = (0, 0);
    for frame in 0..6 {
        t += DT;
        for (i, id) in ids.iter().enumerate() {
            let mut inp = input(Vec3::new(i as f32 * 2.0, 0.0, 0.0), t);
            inp.params[0] = Vec4::new(i as f32 + 0.5, 0.0, 0.0, 0.0);
            inp.user = 100 + i as u32;
            inp.extra_spawns = if frame == 3 { 8 } else { 0 };
            types(gpu).set_input(*id, inp);
        }
        gpu.update();
        match frame {
            3 => many_spawn = dispatches(gpu, "sparks"),
            5 => many_idle = dispatches(gpu, "sparks"),
            _ => {}
        }
    }
    println!(
        "dispatches per frame: 1 instance {one_spawn} (spawning) / {one_idle}; \
         24 instances {many_spawn} / {many_idle}"
    );
    assert_eq!(
        one_spawn, many_spawn,
        "the dispatch count does not depend on the instances"
    );
    assert_eq!(
        one_idle, many_idle,
        "the dispatch count does not depend on the instances"
    );
    // Freeze and read: each instance's particles are in its own slice, with its own parameters.
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let (b, (stride, _)) = {
        let t = gpu.world().resource::<ParticleTypes>();
        (
            t.buffers(&SPARKS).unwrap().clone(),
            t.geometry(&SPARKS).unwrap(),
        )
    };
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let look: Vec<ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    let mut per_row = std::collections::BTreeMap::<u32, u32>::new();
    for (i, c) in core.iter().enumerate() {
        if c.life <= 0.0 {
            continue;
        }
        let row = i as u32 / stride;
        *per_row.entry(row).or_default() += 1;
        let l = &look[i];
        // custom = (params[0].x, emit_user, spawn_t, instance.user), the instance's own.
        let want = ids
            .iter()
            .position(|id| id.row() == row)
            .expect("row of an instance");
        assert_eq!(
            l.custom.x,
            want as f32 + 0.5,
            "slot {i}: params of instance {want}"
        );
        assert_eq!(
            l.custom.w,
            100.0 + want as f32,
            "slot {i}: user of instance {want}"
        );
        assert_eq!(
            c.pos.x,
            want as f32 * 2.0,
            "slot {i}: position of instance {want}"
        );
    }
    assert_eq!(per_row.len(), 24, "{per_row:?}");
    assert!(per_row.values().all(|n| *n == 8), "8 each: {per_row:?}");
}

#[prism_test]
fn emits_land_where_they_were_emitted(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 1000.0);
    define(
        gpu,
        &IMPACTS,
        Emitter::new(h).capacity(64).budget(64 * 4).emit_slices(2),
    );
    arena_ready(gpu, &IMPACTS);
    {
        let mut t = types(gpu);
        assert!(t.emit(&IMPACTS, Vec3::new(1.0, 2.0, 3.0), Vec3::Y, 5, 7));
        assert!(t.emit(&IMPACTS, Vec3::new(-4.0, 0.5, 0.0), Vec3::X, 3, 9));
        // An undefined type is refused, not ignored.
        assert!(!t.emit(&EmitterType::new("nowhere"), Vec3::ZERO, Vec3::Y, 1, 1));
    }
    running(gpu, "impacts");
    gpu.update_n(3);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = gpu
        .world()
        .resource::<ParticleTypes>()
        .buffers(&IMPACTS)
        .unwrap()
        .clone();
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let look: Vec<ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    let mut a = 0;
    let mut c = 0;
    for (i, p) in core.iter().enumerate() {
        if p.life <= 0.0 {
            continue;
        }
        match look[i].custom.y as u32 {
            7 => {
                a += 1;
                assert_eq!(p.pos, Vec3::new(1.0, 2.0, 3.0));
                assert_eq!(look[i].color.truncate(), Vec3::Y);
            }
            9 => {
                c += 1;
                assert_eq!(p.pos, Vec3::new(-4.0, 0.5, 0.0));
                assert_eq!(look[i].color.truncate(), Vec3::X);
            }
            u => panic!("slot {i}: user {u}"),
        }
    }
    assert_eq!((a, c), (5, 3));
    // Two emit slices were taken from the budget; no owner instance exists.
    let d = gpu.world().resource::<ParticleDiagnostics>();
    let t = d.get("impacts").unwrap();
    assert_eq!((t.slices_used, t.instances), (2, 0), "{t:?}");
    assert!(!t.saturated);
}

#[prism_test]
fn a_full_type_refuses_or_steals_and_says_so(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 1000.0);
    define(
        gpu,
        &SMALL_SKIP,
        Emitter::new(h.clone()).capacity(16).budget(16 * 4),
    );
    define(
        gpu,
        &SMALL_STEAL,
        Emitter::new(h)
            .capacity(16)
            .budget(16 * 4)
            .on_budget_full(BudgetPolicy::Steal),
    );
    arena_ready(gpu, &SMALL_SKIP);
    arena_ready(gpu, &SMALL_STEAL);
    let mut skip_ids = Vec::new();
    let mut steal_ids = Vec::new();
    {
        let mut t = types(gpu);
        for _ in 0..4 {
            skip_ids.push(t.start(&SMALL_SKIP, input(Vec3::ZERO, 0.0)).unwrap());
            steal_ids.push(t.start(&SMALL_STEAL, input(Vec3::ZERO, 0.0)).unwrap());
        }
        // The fifth: refused, or it takes the oldest's slice.
        assert_eq!(
            t.start(&SMALL_SKIP, input(Vec3::ZERO, 0.0)),
            Err(StartError::BudgetFull)
        );
        let fifth = t.start(&SMALL_STEAL, input(Vec3::ZERO, 0.0)).unwrap();
        assert_eq!(fifth.row(), steal_ids[0].row(), "the oldest slice");
        assert!(!t.is_running(steal_ids[0]), "the old tenant is gone");
        assert!(t.is_running(steal_ids[1]));
    }
    running(gpu, "small_skip");
    running(gpu, "small_steal");
    gpu.update_n(3);
    let d = gpu.world().resource::<ParticleDiagnostics>();
    let (a, b) = (d.get("small_skip").unwrap(), d.get("small_steal").unwrap());
    assert!(a.saturated && a.refused == 1 && a.stolen == 0, "{a:?}");
    assert!(b.saturated && b.stolen == 1 && b.refused == 0, "{b:?}");
    assert_eq!((a.slices_used, a.slices_total), (4, 4));
    assert!(d.any_saturated());
    // Releasing frees a slice (after the clearing frame), and the type recovers.
    {
        let mut t = types(gpu);
        t.release(skip_ids[0]);
    }
    gpu.update_n(4);
    assert!(
        types(gpu)
            .start(&SMALL_SKIP, input(Vec3::ZERO, 0.0))
            .is_ok(),
        "a released slice is free again"
    );
    gpu.update_n(120);
    let d = gpu.world().resource::<ParticleDiagnostics>();
    assert!(
        !d.get("small_skip").unwrap().saturated,
        "recovered after 60 quiet frames"
    );
}

#[prism_test]
fn per_meter_lays_particles_along_the_motion(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 1000.0);
    define(
        gpu,
        &TRAIL,
        Emitter::new(h).capacity(256).spawn(Spawn::per_meter(10.0)),
    );
    arena_ready(gpu, &TRAIL);
    let id = types(gpu).start(&TRAIL, input(Vec3::ZERO, 0.0)).unwrap();
    running(gpu, "trail");
    // 30 frames at 0.1 m per frame along +X: 3 m, 10 particles per meter.
    let mut time = 0.0;
    for k in 0..=30 {
        time += DT;
        types(gpu).set_input(id, input(Vec3::new(0.1 * k as f32, 0.0, 0.0), time));
        gpu.update();
    }
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = gpu
        .world()
        .resource::<ParticleTypes>()
        .buffers(&TRAIL)
        .unwrap()
        .clone();
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let mut xs: Vec<f32> = core
        .iter()
        .filter(|p| p.life > 0.0)
        .map(|p| p.pos.x)
        .collect();
    xs.sort_by(f32::total_cmp);
    // About 30 particles (1 per 0.1 m, the accumulator floors), in [0, 3] and spread out.
    assert!((28..=31).contains(&xs.len()), "{} particles", xs.len());
    assert!(
        xs[0] >= -1e-3 && *xs.last().unwrap() <= 3.0 + 1e-3,
        "{xs:?}"
    );
    let gaps: Vec<f32> = xs.windows(2).map(|w| w[1] - w[0]).collect();
    let max_gap = gaps.iter().cloned().fold(0.0, f32::max);
    assert!(
        max_gap < 0.25,
        "evenly laid along the path: max gap {max_gap}"
    );
    println!("per_meter: {} particles, max gap {max_gap}", xs.len());
}

static BUSY: EmitterType = EmitterType::new("busy");

/// The dispatches cover the slices in use *now*: releasing the busy top slices lets them shrink
/// (prism-9g0.34), the instances that stay keep simulating, and the slices come back when needed.
#[prism_test]
fn the_dispatches_follow_the_live_slices(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 1000.0);
    define(gpu, &BUSY, Emitter::new(h).capacity(16).budget(16 * 16));
    arena_ready(gpu, &BUSY);
    let ids: Vec<InstanceId> = (0..12)
        .map(|i| {
            types(gpu)
                .start(&BUSY, input(Vec3::new(i as f32, 0.0, 0.0), 0.0))
                .unwrap()
        })
        .collect();
    running(gpu, "busy");
    let covered = |gpu: &GpuTestContext| {
        gpu.world()
            .resource::<ParticleDiagnostics>()
            .get("busy")
            .map_or(0, |t| t.slices_covered)
    };
    let mut t = DT;
    for _ in 0..4 {
        t += DT;
        for (i, id) in ids.iter().enumerate() {
            let mut inp = input(Vec3::new(i as f32, 0.0, 0.0), t);
            inp.extra_spawns = 2;
            types(gpu).set_input(*id, inp);
        }
        gpu.update();
    }
    assert_eq!(covered(gpu), 12, "twelve instances, twelve slices");
    for id in &ids[4..] {
        types(gpu).release(*id);
    }
    gpu.update_n(4);
    assert_eq!(covered(gpu), 4, "the top eight slices are free again");
    // The four that stay still run: they spawn, and what they spawned ages.
    for _ in 0..4 {
        t += DT;
        for (i, id) in ids[..4].iter().enumerate() {
            let mut inp = input(Vec3::new(i as f32, 0.0, 0.0), t);
            inp.extra_spawns = 2;
            types(gpu).set_input(*id, inp);
        }
        gpu.update();
    }
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let (b, (stride, _)) = {
        let tys = gpu.world().resource::<ParticleTypes>();
        (
            tys.buffers(&BUSY).unwrap().clone(),
            tys.geometry(&BUSY).unwrap(),
        )
    };
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let mut per_row = std::collections::BTreeMap::<u32, u32>::new();
    for (i, c) in core.iter().enumerate() {
        if c.life > 0.0 {
            *per_row.entry(i as u32 / stride).or_default() += 1;
        }
    }
    assert_eq!(
        per_row.keys().copied().collect::<Vec<_>>(),
        vec![0, 1, 2, 3],
        "nothing is left in the released slices: {per_row:?}"
    );
    assert!(per_row.values().all(|n| *n == 16), "{per_row:?}");
    // And the slices come back.
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )));
    let again = types(gpu).start(&BUSY, input(Vec3::ZERO, 0.0)).unwrap();
    assert_eq!(again.row(), 4, "the lowest free row");
    gpu.update_n(3);
    assert_eq!(covered(gpu), 5);
}
