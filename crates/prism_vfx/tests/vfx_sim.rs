//! `prism_test::VfxSim` (prism-9g0.33.13): a whole `Vfx` or `EmitterSet` played headless for N fixed
//! steps, with sub-emitters, a track's event and a canonical read of the particles.

use bevy::prelude::*;
use prism_test::{GpuTestContext, VfxSim, prism_test};
use prism_vfx::Spawn;
use prism_vfx::prelude::*;

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/scatter.wesl", capacity = 64)]
struct Scatter {
    #[param]
    life: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/param_probe.wesl", capacity = 256)]
struct Probe {
    #[param]
    bias: f32,
}

fn setup(app: &mut App) {
    app.add_vfx_module_data::<Scatter>()
        .add_vfx_module_data::<Probe>();
}

/// Ten scattered parents that live 0.3 s, three children where each died, and an event at 0.3 s.
fn blast(sim: &mut VfxSim) -> Handle<Vfx> {
    let parent = sim.add_asset(Scatter { life: 0.3 });
    let child = sim.add_asset(Probe { bias: 0.0 });
    sim.add_vfx(
        Vfx::new()
            .duration(2.0)
            .emitter(
                "parents",
                Emitter::new(parent)
                    .capacity(64)
                    .spawn(Spawn::burst(10))
                    .max_lifetime(0.3),
            )
            .emitter(
                "kids",
                Emitter::new(child)
                    .capacity(64)
                    .spawn(Spawn::on_death_of("parents", 3))
                    .max_lifetime(50.0),
            )
            .track(EventTrack::new("Boom").at(0.3)),
    )
}

#[prism_test]
fn a_vfx_with_a_sub_emitter_and_a_track_plays_step_for_step(gpu: &mut GpuTestContext) {
    let mut sim = VfxSim::new(gpu, setup);
    let vfx = blast(&mut sim);
    sim.collect::<VfxEvent>();
    sim.play(VfxPlayer::new(vfx).with_seed(5));
    assert_eq!(sim.vfx_player().time(), 0.0, "the clock starts at 0");
    sim.run_seconds(0.2);
    assert_eq!(sim.alive::<Scatter>(), 10, "the burst, alive until 0.3 s");
    assert_eq!(sim.alive::<Probe>(), 0);
    assert!(
        sim.messages::<VfxEvent>().is_empty(),
        "the event is at 0.3 s"
    );
    sim.run_seconds(0.2);
    assert_eq!(sim.alive::<Scatter>(), 0, "they died of old age");
    assert_eq!(sim.alive::<Probe>(), 30, "three children where each died");
    let events = sim.messages::<VfxEvent>();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].name, "Boom");
    assert!(
        (sim.vfx_player().time() - 0.4).abs() < 1e-3,
        "{}",
        sim.vfx_player().time()
    );
    // The same read twice is the same set, in the same canonical order.
    let a = sim.read::<Probe>();
    let b = sim.read::<Probe>();
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

/// The particles of a run, in canonical order, as text.
fn run(seed: u32, steps: u32) -> Option<String> {
    let mut gpu = GpuTestContext::new()?;
    let mut sim = VfxSim::new(&mut gpu, setup);
    let vfx = blast(&mut sim);
    sim.play(VfxPlayer::new(vfx).with_seed(seed));
    sim.steps(steps);
    Some(format!("{:?}", sim.read::<Scatter>()))
}

#[test]
fn the_same_seed_and_steps_give_the_same_particles_whatever_the_slots() {
    let (Some(a), Some(b), Some(c)) = (run(11, 9), run(11, 9), run(12, 9)) else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    assert_eq!(a, b, "bit for bit, in canonical order");
    assert_ne!(a, c, "another seed scatters them elsewhere");
    assert!(a.len() > 100, "ten particles were read: {a}");
}

#[prism_test]
fn an_emitter_set_plays_too(gpu: &mut GpuTestContext) {
    let mut sim = VfxSim::new(gpu, setup);
    let module = sim.add_asset(Scatter { life: 10.0 });
    let set = sim.add_set(EmitterSet::single(
        Emitter::new(module)
            .capacity(64)
            .spawn(Spawn::rate(120.0))
            .max_lifetime(10.0),
    ));
    sim.play(VfxPlayer::new(set).with_seed(3));
    sim.run_seconds(0.5);
    // 120 a second for 0.5 s: 60 (the rate is exact over fixed steps).
    assert_eq!(sim.alive::<Scatter>(), 60);
    assert_eq!(sim.step_count(), 30);
}

#[prism_test]
fn a_spawner_edited_on_the_asset_changes_what_the_live_player_spawns(gpu: &mut GpuTestContext) {
    let mut sim = VfxSim::new(gpu, setup);
    let probe = sim.add_asset(Probe { bias: 0.0 });
    let vfx = sim.add_vfx(
        Vfx::new().looping().duration(4.0).emitter(
            "kids",
            Emitter::new(probe)
                .capacity(256)
                .spawn(Spawn::rate(60.0))
                .max_lifetime(50.0),
        ),
    );
    sim.play(VfxPlayer::new(vfx.clone()).with_seed(3));
    sim.run_seconds(0.5);
    let slow = sim.alive::<Probe>();
    assert!(
        (20..=40).contains(&slow),
        "60 a second for half a second: {slow}"
    );
    // The inspector's live edit: mutate the asset. The player keeps its particles and spawns on
    // the new schedule from the next frame on.
    {
        let mut vfxs = sim.gpu().world_mut().resource_mut::<Assets<Vfx>>();
        let mut v = vfxs.get_mut(&vfx).unwrap();
        assert!(v.set_spawners("kids", vec![Spawn::rate(240.0)]));
    }
    sim.run_seconds(0.5);
    let fast = sim.alive::<Probe>();
    assert!(
        fast >= slow + 90 && fast <= slow + 140,
        "240 a second for half a second on top of {slow}: {fast}"
    );
    assert!(
        sim.vfx_player().time() > 0.9,
        "the player was not restarted by the edit: {}",
        sim.vfx_player().time()
    );
}
