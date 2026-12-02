//! `VfxPlayer` lifecycle (VFX session V2): one-shots that despawn themselves, looping effects
//! stopped gracefully or immediately, prewarm, pause, time scale, seek, a full budget, a sub-emitter
//! inside a set, and frustum culling. Everything is headless and runs at a fixed 1/60 s step.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::Spawn;
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/steady.wesl", capacity = 256)]
struct Steady {
    #[param]
    life: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/shell.wesl", capacity = 256)]
struct Shell {
    #[param]
    life: f32,
    #[param]
    speed: f32,
}

const DT: f32 = 1.0 / 60.0;

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module::<Steady>()
        .add_vfx_module::<Shell>();
    gpu.set_frame_budget(4000);
}

fn steady(gpu: &mut GpuTestContext, life: f32) -> Handle<Steady> {
    gpu.world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life })
}

fn add_set(gpu: &mut GpuTestContext, set: EmitterSet) -> Handle<EmitterSet> {
    gpu.world_mut()
        .resource_mut::<Assets<EmitterSet>>()
        .add(set)
}

fn state(gpu: &GpuTestContext, e: Entity) -> Option<VfxState> {
    gpu.world().get::<VfxPlayer>(e).map(|p| p.state())
}

fn diag(gpu: &GpuTestContext, name: &str) -> prism_particles::TypeDiagnostics {
    gpu.world()
        .resource::<ParticleDiagnostics>()
        .types
        .iter()
        .find(|t| t.name.contains(name))
        .cloned()
        .unwrap_or_else(|| panic!("no type `{name}`"))
}

/// The name of the (only) emitter type of a module: derived types are `<module>#<hash>`.
fn alive_of(gpu: &GpuTestContext, module: &str) -> u32 {
    diag(gpu, module).alive
}

/// Waits until the type has recorded dispatches (the shaders are compiled).
fn running(gpu: &mut GpuTestContext, module: &'static str) {
    gpu.update_until("the type to run", 2400, move |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .types
            .iter()
            .any(|t| t.name.contains(module) && t.dispatches > 0)
    });
}

#[prism_test]
fn play_vfx_plays_once_and_despawns_itself(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 0.5);
    // Bounded lifetime declared: `Finished` needs no readback.
    let set = add_set(
        gpu,
        EmitterSet::single(
            Emitter::new(h)
                .spawn(Spawn::burst(50))
                .max_lifetime(0.5)
                .with_stats(),
        ),
    );
    let e = {
        let w = gpu.world_mut();
        let mut commands = w.commands();
        let e = commands
            .play_vfx(set, Transform::from_xyz(1.0, 2.0, 3.0))
            .id();
        w.flush();
        e
    };
    running(gpu, "steady");
    let mut seen_stopping = false;
    let mut frames_to_finish = 0;
    let mut most_alive = 0;
    for _ in 0..400 {
        gpu.update();
        frames_to_finish += 1;
        most_alive = most_alive.max(alive_of(gpu, "steady"));
        match state(gpu, e) {
            Some(VfxState::Stopping) => seen_stopping = true,
            Some(VfxState::Finished) | None => break,
            _ => {}
        }
    }
    assert!(
        seen_stopping,
        "the burst ended and the effect drained first"
    );
    // The player despawned its entity when it was `Finished`.
    gpu.update_n(2);
    assert!(gpu.world().get_entity(e).is_err(), "despawned");
    // The slice went back to the arena: nothing is taken any more.
    gpu.update_n(6);
    assert_eq!(diag(gpu, "steady").instances, 0);
    println!("play_vfx: finished {frames_to_finish} frames after the shaders were ready");
}

#[prism_test]
fn a_graceful_stop_waits_for_the_last_particle(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 0.4);
    // No `max_lifetime`: the end is found by readback.
    let set = add_set(
        gpu,
        EmitterSet::single(Emitter::new(h).spawn(Spawn::rate(300.0)).with_stats()),
    );
    let e = gpu.spawn((
        VfxPlayer::new(set).looping().despawn_when_finished(),
        Transform::default(),
    ));
    running(gpu, "steady");
    gpu.update_n(40);
    assert_eq!(state(gpu, e), Some(VfxState::Playing));
    assert!(alive_of(gpu, "steady") > 50, "it is playing");
    gpu.world_mut()
        .get_mut::<VfxPlayer>(e)
        .unwrap()
        .stop(StopMode::Graceful);
    gpu.update();
    assert_eq!(state(gpu, e), Some(VfxState::Stopping));
    // No new spawns, but the particles alive are still there: not finished yet.
    gpu.update_n(5);
    assert_eq!(
        state(gpu, e),
        Some(VfxState::Stopping),
        "particles are still alive"
    );
    let mut frames = 0;
    while gpu.world().get_entity(e).is_ok() && frames < 600 {
        gpu.update();
        frames += 1;
    }
    assert!(
        gpu.world().get_entity(e).is_err(),
        "despawned after Finished"
    );
    // Lifetimes are 0.4 s: it cannot have ended much before 24 frames after the stop.
    assert!(frames >= 12, "ended {frames} frames after the stop");
    gpu.update_n(6);
    assert_eq!(alive_of(gpu, "steady"), 0);
}

#[prism_test]
fn an_immediate_stop_clears_everything_this_frame(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 100.0);
    let set = add_set(
        gpu,
        EmitterSet::single(Emitter::new(h).spawn(Spawn::rate(300.0)).with_stats()),
    );
    let e = gpu.spawn((
        VfxPlayer::new(set).despawn_when_finished(),
        Transform::default(),
    ));
    running(gpu, "steady");
    gpu.update_n(30);
    assert!(alive_of(gpu, "steady") > 100);
    gpu.world_mut()
        .get_mut::<VfxPlayer>(e)
        .unwrap()
        .stop(StopMode::Immediate);
    gpu.update();
    assert!(
        gpu.world().get_entity(e).is_err(),
        "finished and despawned at once"
    );
    gpu.update_n(10);
    assert_eq!(alive_of(gpu, "steady"), 0, "the particles went with it");
}

#[prism_test]
fn prewarm_starts_warm_and_pause_holds(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 100.0);
    let set = add_set(
        gpu,
        EmitterSet::single(Emitter::new(h).spawn(Spawn::rate(120.0)).with_stats()),
    );
    let e = gpu.spawn((
        VfxPlayer::new(set).looping().with_prewarm(1.0),
        Transform::default(),
    ));
    running(gpu, "steady");
    // The prewarm is a few hidden frames; then it plays with ~120 particles already alive.
    gpu.update_until("the prewarm to end", 200, |w: &mut World| {
        w.get::<VfxPlayer>(e)
            .is_some_and(|p| p.state() == VfxState::Playing)
    });
    gpu.update_n(8);
    let warm = alive_of(gpu, "steady");
    assert!(
        (100..=140).contains(&warm),
        "{warm} alive after a 1 s prewarm at 120/s"
    );
    assert!(gpu.world().get::<VfxPlayer>(e).unwrap().time() >= 1.0);
    // Pause: nothing spawns, nothing moves.
    gpu.world_mut().get_mut::<VfxPlayer>(e).unwrap().pause();
    gpu.update_n(8);
    let held = alive_of(gpu, "steady");
    gpu.update_n(30);
    assert_eq!(alive_of(gpu, "steady"), held, "paused");
    let t = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    gpu.update_n(5);
    assert_eq!(
        gpu.world().get::<VfxPlayer>(e).unwrap().time(),
        t,
        "the clock holds"
    );
    // Time scale 2: the clock runs twice as fast.
    {
        let mut w = gpu.world_mut().get_mut::<VfxPlayer>(e).unwrap();
        w.resume();
        w.set_time_scale(2.0);
    }
    gpu.update_n(30);
    let dt = gpu.world().get::<VfxPlayer>(e).unwrap().time() - t;
    assert!((0.9..=1.1).contains(&dt), "30 frames at 2x = 1 s, got {dt}");
}

#[prism_test]
fn seek_goes_to_the_time(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 100.0);
    let set = add_set(
        gpu,
        EmitterSet::single(Emitter::new(h).spawn(Spawn::rate(100.0)).with_stats()),
    );
    let e = gpu.spawn((VfxPlayer::new(set).looping(), Transform::default()));
    running(gpu, "steady");
    gpu.update_n(120);
    // Back to 0.5 s: restarts and fast-forwards (hidden), so it has ~50 particles, not 200.
    gpu.world_mut().get_mut::<VfxPlayer>(e).unwrap().seek(0.5);
    gpu.update_until("the seek to land", 200, |w: &mut World| {
        w.get::<VfxPlayer>(e)
            .is_some_and(|p| p.state() == VfxState::Playing)
    });
    gpu.update_n(10);
    let t = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    assert!((0.5..0.75).contains(&t), "time {t}");
    let n = alive_of(gpu, "steady");
    assert!(
        (45..=80).contains(&n),
        "{n} alive at ~0.6 s of a 100/s effect"
    );
}

#[prism_test]
fn a_full_budget_skips_the_player_and_says_so(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 100.0);
    // One slice: a second instance does not fit.
    let set = add_set(
        gpu,
        EmitterSet::single(
            Emitter::new(h)
                .capacity(64)
                .budget(64)
                .spawn(Spawn::rate(10.0))
                .on_budget_full(BudgetPolicy::Skip),
        ),
    );
    let first = gpu.spawn((VfxPlayer::new(set.clone()), Transform::default()));
    running(gpu, "steady");
    let second = gpu.spawn((VfxPlayer::new(set), Transform::default()));
    gpu.update_n(4);
    let p = gpu.world().get::<VfxPlayer>(second).unwrap();
    assert!(
        p.was_skipped() && p.is_finished(),
        "the second one did not start"
    );
    assert_eq!(state(gpu, first), Some(VfxState::Playing));
    gpu.update_n(4);
    let d = diag(gpu, "steady");
    assert!(d.saturated && d.refused >= 1, "{d:?}");
}

#[prism_test]
fn a_set_can_hold_a_sub_emitter(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (hp, hc) = {
        let mut a = gpu.world_mut().resource_mut::<Assets<Shell>>();
        (
            a.add(Shell {
                life: 0.5,
                speed: 1.0,
            }),
            a.add(Shell {
                life: 0.5,
                speed: 0.5,
            }),
        )
    };
    let set = add_set(
        gpu,
        EmitterSet::new()
            .emitter(
                "parent",
                Emitter::new(hp)
                    .spawn(Spawn::burst(40))
                    .max_lifetime(0.5)
                    .with_stats(),
            )
            .emitter(
                "child",
                Emitter::new(hc)
                    .spawn(Spawn::on_death_of("parent", 3))
                    .max_lifetime(0.5)
                    .with_stats(),
            ),
    );
    let e = gpu.spawn((
        VfxPlayer::new(set).despawn_when_finished(),
        Transform::default(),
    ));
    running(gpu, "shell");
    // The children come from the parent's deaths: 40 parents, 3 each.
    let mut max_alive = 0;
    for _ in 0..300 {
        gpu.update();
        let total: u32 = gpu
            .world()
            .resource::<ParticleDiagnostics>()
            .types
            .iter()
            .map(|t| t.alive)
            .sum();
        max_alive = max_alive.max(total);
        if gpu.world().get_entity(e).is_err() {
            break;
        }
    }
    assert!(
        gpu.world().get_entity(e).is_err(),
        "finished only after the children died too"
    );
    assert!(
        max_alive >= 120,
        "children existed: up to {max_alive} alive"
    );
}

#[prism_test]
fn a_culled_instance_is_not_drawn_and_not_simulated_on_request(gpu: &mut GpuTestContext) {
    setup(gpu);
    // A camera looking down -Z from the origin.
    gpu.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 0.0, 0.0).looking_at(Vec3::NEG_Z, Vec3::Y),
    ));
    let mk = |gpu: &mut GpuTestContext, simulate: bool| {
        let h = steady(gpu, 100.0);
        add_set(
            gpu,
            EmitterSet::single(
                Emitter::new(h)
                    .capacity(64)
                    .budget(64 * 4)
                    .spawn(Spawn::rate(120.0))
                    .max_lifetime(100.0)
                    .bounds(Bounds::radius(1.0))
                    .simulate_when_culled(simulate)
                    .with_stats(),
            ),
        )
    };
    let (sim_set, frozen_set) = (mk(gpu, true), mk(gpu, false));
    // Both behind the camera: outside its frustum. A visible one of the first type, in front.
    let behind = Transform::from_xyz(0.0, 0.0, 30.0);
    let front = Transform::from_xyz(0.0, 0.0, -10.0);
    gpu.spawn((VfxPlayer::new(sim_set.clone()), behind));
    gpu.spawn((VfxPlayer::new(frozen_set), behind));
    running(gpu, "steady");
    // Let the camera's frustum exist and the culling take effect.
    gpu.update_n(60);
    let frozen = gpu
        .world()
        .resource::<ParticleDiagnostics>()
        .types
        .iter()
        .filter(|t| t.name.contains("steady"))
        .map(|t| (t.culled, t.alive, t.drawn))
        .collect::<Vec<_>>();
    // Two types: the simulated culled one has particles that are not drawn; the frozen one has none.
    assert!(
        frozen.iter().any(|(c, a, d)| *c == 1 && *a > 20 && *d == 0),
        "culled but simulated: alive, not drawn: {frozen:?}"
    );
    assert!(
        frozen.iter().any(|(c, a, d)| *c == 1 && *a == 0 && *d == 0),
        "culled and not simulated: nothing spawned: {frozen:?}"
    );
    // Add a visible instance of the simulated type: it is drawn.
    gpu.spawn((VfxPlayer::new(sim_set), front));
    gpu.update_n(60);
    let d = gpu
        .world()
        .resource::<ParticleDiagnostics>()
        .types
        .iter()
        .filter(|t| t.name.contains("steady") && t.culled == 1 && t.instances == 2)
        .map(|t| (t.alive, t.drawn))
        .next()
        .expect("the simulated type has two instances, one culled");
    assert!(
        d.1 > 20 && d.1 < d.0,
        "drawn {} of {} alive: the culled instance's are left out",
        d.1,
        d.0
    );
}

/// A `ParticleEmitter` entity follows `VfxQuality` like a player does, and its own `Lod`
/// (prism-9g0.33.7).
#[prism_test]
fn a_particle_emitter_follows_the_vfx_quality(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = steady(gpu, 1000.0);
    let e = gpu
        .world_mut()
        .spawn((
            ParticleEmitter::new(
                Emitter::new(h)
                    .capacity(64)
                    .spawn(Spawn::rate(30.0))
                    .with_stats(),
            ),
            Transform::IDENTITY,
        ))
        .id();
    gpu.update_until("the emitter's state", 1800, |w: &mut World| {
        w.get::<prism_particles::ParticleEmitterState>(e).is_some()
    });
    let scale = |gpu: &GpuTestContext| {
        let s = gpu
            .world()
            .get::<prism_particles::ParticleEmitterState>(e)
            .unwrap();
        gpu.world()
            .resource::<ParticleTypes>()
            .input(s.instance)
            .unwrap()
            .spawn_scale
    };
    gpu.update_n(3);
    assert_eq!(scale(gpu), 1.0);
    gpu.world_mut()
        .resource_mut::<VfxQuality>()
        .set_level(QualityLevel::Low);
    gpu.update_n(3);
    assert_eq!(scale(gpu), 0.25, "Low quality: a quarter of the spawners");
    gpu.world_mut()
        .resource_mut::<VfxQuality>()
        .set_level(QualityLevel::Epic);
    gpu.update_n(3);
    assert_eq!(scale(gpu), 1.5);
}
