//! The tools' view of the effects (V6): solo and mute per emitter and track on a player, the
//! [`VfxModel`] snapshot (players, emitters, tracks, parameters, per-type numbers) and which
//! effects and players use each module asset. Headless, at a fixed 1/60 s step.

use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::Spawn;
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::tools::{ModuleUser, VfxModel, VfxTools};

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/steady.wesl", capacity = 256)]
struct Steady {
    #[param]
    life: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/param_probe.wesl", capacity = 64)]
struct Probe {
    #[param]
    bias: f32,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            1.0 / 60.0,
        )))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module_data::<Steady>()
        .add_vfx_module_data::<Probe>();
    gpu.set_frame_budget(6000);
}

fn model(gpu: &mut GpuTestContext) -> VfxModel {
    gpu.world_mut()
        .run_system_once(|tools: VfxTools| tools.describe())
        .unwrap()
}

#[prism_test]
fn solo_and_mute_switch_emitters_and_tracks_per_player(gpu: &mut GpuTestContext) {
    setup(gpu);
    let steady = gpu
        .world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life: 100.0 });
    let probe = gpu
        .world_mut()
        .resource_mut::<Assets<Probe>>()
        .add(Probe { bias: 0.0 });
    let vfx = gpu.world_mut().resource_mut::<Assets<Vfx>>().add(
        Vfx::new()
            .looping()
            .duration(10.0)
            .param("scale", 1.0f32)
            .emitter(
                "smoke",
                Emitter::new(steady)
                    .capacity(256)
                    .budget(1024)
                    .spawn(Spawn::rate(20.0))
                    .max_lifetime(100.0)
                    .with_stats(),
            )
            .emitter(
                "sparks",
                Emitter::new(probe)
                    .capacity(64)
                    .budget(256)
                    .spawn(Spawn::rate(20.0))
                    .max_lifetime(100.0)
                    .with_stats(),
            )
            .track(
                LightTrack::new(ParticleCurve::constant(1000.0))
                    .duration(9.0)
                    .named("flash"),
            )
            .track(LightTrack::new(ParticleCurve::constant(500.0)).duration(9.0)),
    );
    let w = gpu.world_mut();
    let a = w.spawn((VfxPlayer::new(vfx.clone()), Name::new("a"))).id();
    let b = w.spawn((VfxPlayer::new(vfx.clone()), Name::new("b"))).id();
    gpu.update_until("both players to run", 3000, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .types
            .iter()
            .filter(|t| t.alive > 0)
            .count()
            == 2
    });
    gpu.update_n(30);

    // The snapshot: two players of one effect, two emitters and two tracks each.
    let m = model(gpu);
    assert_eq!(m.players.len(), 2);
    let pa = m.player(a).unwrap();
    assert_eq!(pa.name, "a");
    assert_eq!(
        pa.emitters
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        ["smoke", "sparks"]
    );
    assert_eq!(pa.emitters[0].module, "steady");
    assert!(
        pa.emitters
            .iter()
            .all(|e| e.on && !e.muted && e.alive.is_some())
    );
    assert_eq!(
        pa.tracks
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["flash", "#1"]
    );
    assert_eq!(pa.tracks[0].kind, "Light");
    assert_eq!(pa.params.len(), 1);
    assert!(pa.looping && pa.duration == Some(10.0) && pa.time > 0.2);
    assert_eq!(
        m.types.len(),
        2,
        "one type per emitter, shared by both players"
    );
    assert!(
        m.types
            .iter()
            .all(|t| t.diag.instances == 2 && t.diag.dispatches > 0),
        "{:?}",
        m.types.iter().map(|t| &t.diag).collect::<Vec<_>>()
    );
    // Who uses each module asset: one emitter of the Vfx, played by both.
    let users = m.users_of(m.players[0].emitters[0].module_asset.unwrap());
    assert_eq!(users.len(), 1);
    match &users[0] {
        ModuleUser::Vfx {
            emitter,
            players,
            label,
            ..
        } => {
            assert_eq!(emitter, "smoke");
            assert_eq!(players.len(), 2);
            assert_eq!(label, "(code) Vfx");
        }
        other => panic!("{other:?}"),
    }

    // Mute "sparks" on a: it stops spawning (and is hidden), b is unaffected.
    let alive = |gpu: &mut GpuTestContext, who: Entity, emitter: usize| {
        model(gpu).player(who).unwrap().emitters[emitter]
            .alive
            .unwrap_or(0)
    };
    let (a0, b0) = (alive(gpu, a, 1), alive(gpu, b, 1));
    gpu.world_mut()
        .get_mut::<VfxPlayer>(a)
        .unwrap()
        .mute(VfxPart::emitter("sparks"));
    gpu.update_n(90);
    let (a1, b1) = (alive(gpu, a, 1), alive(gpu, b, 1));
    assert!(a1 <= a0 + 2, "a muted emitter spawns nothing: {a0} -> {a1}");
    assert!(
        b1 > b0 + 20,
        "the other player's is not muted: {b0} -> {b1}"
    );
    let m = model(gpu);
    let pa = m.player(a).unwrap();
    assert!(pa.emitters[1].muted && !pa.emitters[1].on && pa.emitters[0].on);

    // Solo a track: the other (unsoloed) emitters and tracks go quiet on that player only.
    let lights_on = |gpu: &mut GpuTestContext| {
        gpu.world_mut()
            .query::<(&PointLight, &Visibility)>()
            .iter(gpu.world())
            .filter(|(_, v)| **v != Visibility::Hidden)
            .count()
    };
    assert_eq!(lights_on(gpu), 4, "two tracks on each of the two players");
    {
        let mut p = gpu.world_mut().get_mut::<VfxPlayer>(a).unwrap();
        p.clear_mutes();
        p.solo(VfxPart::track("flash"));
    }
    gpu.update_n(30);
    assert_eq!(lights_on(gpu), 3, "a's only soloed track plus b's two");
    let m = model(gpu);
    let pa = m.player(a).unwrap();
    assert!(pa.tracks[0].soloed && pa.tracks[0].on && !pa.tracks[1].on);
    assert!(
        pa.emitters.iter().all(|e| !e.on),
        "a solo silences what is not soloed"
    );
    {
        let mut p = gpu.world_mut().get_mut::<VfxPlayer>(a).unwrap();
        p.clear_mutes();
    }
    gpu.update_n(30);
    assert_eq!(lights_on(gpu), 4);
}

/// An effect the editor owns (`EditorOwned`, U8s) is not in the tools' model: the VFX page lists
/// the game's effects only.
#[prism_test]
fn an_effect_the_editor_owns_is_not_listed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let steady = gpu
        .world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life: 100.0 });
    let vfx = gpu.world_mut().resource_mut::<Assets<Vfx>>().add(
        Vfx::new().looping().duration(10.0).emitter(
            "smoke",
            Emitter::new(steady)
                .capacity(256)
                .budget(1024)
                .spawn(Spawn::rate(20.0))
                .max_lifetime(100.0),
        ),
    );
    let w = gpu.world_mut();
    let game = w
        .spawn((VfxPlayer::new(vfx.clone()), Name::new("game")))
        .id();
    w.spawn((
        VfxPlayer::new(vfx.clone()),
        Name::new("editor"),
        prism_gpu::EditorOwned,
    ));
    gpu.update_n(10);
    let m = model(gpu);
    assert_eq!(
        m.players.len(),
        1,
        "{:?}",
        m.players.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    assert_eq!(m.players[0].entity, game);
}
