//! `Vfx` systems (VFX session V4): the asset built in code and loaded from `.vfx.ron`, inheritance,
//! tracks (a light, an event, a shake), named parameters (in the instance slots, on tracks and bound
//! to a module), quality and distance LOD, and hot reload. Headless, at a fixed 1/60 s step.

use std::time::Duration;

use bevy::asset::LoadState;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::Spawn;
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::types::ParticleCore;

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

const DT: f32 = 1.0 / 60.0;

#[derive(Resource, Default)]
struct Seen(Vec<VfxEvent>);

fn collect(mut events: MessageReader<VfxEvent>, mut seen: ResMut<Seen>) {
    seen.0.extend(events.read().cloned());
}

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
        .add_vfx_module_data::<Steady>()
        .add_vfx_module_data::<Probe>()
        .init_resource::<Seen>()
        .add_systems(Update, collect);
    gpu.set_frame_budget(6000);
}

fn steady(gpu: &mut GpuTestContext, life: f32) -> Handle<Steady> {
    gpu.world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life })
}

fn probe(gpu: &mut GpuTestContext, bias: f32) -> Handle<Probe> {
    gpu.world_mut()
        .resource_mut::<Assets<Probe>>()
        .add(Probe { bias })
}

fn add_vfx(gpu: &mut GpuTestContext, vfx: Vfx) -> Handle<Vfx> {
    gpu.world_mut().resource_mut::<Assets<Vfx>>().add(vfx)
}

fn load_vfx(gpu: &mut GpuTestContext, path: &'static str) -> Handle<Vfx> {
    let h: Handle<Vfx> = gpu.world().resource::<AssetServer>().load(path);
    let id = h.id();
    gpu.update_until("the Vfx to load", 600, move |w: &mut World| {
        w.resource::<Assets<Vfx>>().contains(id)
    });
    h
}

fn play(gpu: &mut GpuTestContext, vfx: &Handle<Vfx>, at: Vec3) -> Entity {
    let w = gpu.world_mut();
    let e = w
        .commands()
        .spawn((VfxPlayer::new(vfx.clone()), Transform::from_translation(at)))
        .id();
    w.flush();
    e
}

#[allow(dead_code)]
fn diag(gpu: &GpuTestContext, name: &str) -> prism_particles::TypeDiagnostics {
    gpu.world()
        .resource::<ParticleDiagnostics>()
        .types
        .iter()
        .find(|t| t.name.contains(name))
        .cloned()
        .unwrap_or_else(|| panic!("no type `{name}`"))
}

fn alive_of(gpu: &GpuTestContext, module: &str) -> u32 {
    gpu.world()
        .resource::<ParticleDiagnostics>()
        .types
        .iter()
        .filter(|t| t.name.contains(module))
        .map(|t| t.alive)
        .sum()
}

fn running(gpu: &mut GpuTestContext, module: &'static str) {
    gpu.update_until("the type to run", 2400, move |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .types
            .iter()
            .any(|t| t.name.contains(module) && t.dispatches > 0)
    });
}

fn lights(gpu: &mut GpuTestContext) -> Vec<(f32, Color, bool)> {
    gpu.world_mut()
        .query::<(&PointLight, &Visibility)>()
        .iter(gpu.world())
        .map(|(l, v)| (l.intensity, l.color, *v == Visibility::Hidden))
        .collect()
}

/// The live particles of the (one) type of module `module`.
fn particles(gpu: &mut GpuTestContext, module: &str) -> Vec<ParticleCore> {
    let buffers = {
        let t = gpu.world().resource::<ParticleTypes>();
        let ty = t.types_of_module(module)[0];
        t.buffers(&ty).expect("the arena exists").clone()
    };
    let core: Vec<ParticleCore> = gpu.read(buffers.particles());
    core.into_iter().filter(|p| p.life > 0.0).collect()
}

#[prism_test]
fn a_vfx_built_in_code_plays_with_its_tracks(gpu: &mut GpuTestContext) {
    setup(gpu);
    let camera = gpu.spawn((
        Camera3d::default(),
        Transform::default(),
        CameraShake::default(),
    ));
    let h = steady(gpu, 0.5);
    let vfx = add_vfx(
        gpu,
        Vfx::new()
            .duration(0.6)
            .emitter(
                "core",
                Emitter::new(h)
                    .spawn(Spawn::burst(30))
                    .max_lifetime(0.5)
                    .with_stats(),
            )
            .track(
                LightTrack::new(ParticleCurve::keys([(0.0, 0.0), (0.1, 500.0), (0.4, 0.0)]))
                    .named("flash"),
            )
            .track(EventTrack::new("Boom").at(0.2))
            .track(CameraShakeTrack::new(0.6, 0.3)),
    );
    // The duration is the declared one; the effect has what it asks for.
    assert_eq!(
        gpu.world()
            .resource::<Assets<Vfx>>()
            .get(&vfx)
            .unwrap()
            .tracks()
            .len(),
        3
    );
    running_after_play(gpu, &vfx);
    let (mut peak_light, mut peak_trauma, mut finished) = (0.0f32, 0.0f32, false);
    for _ in 0..300 {
        gpu.update();
        peak_light = peak_light.max(lights(gpu).iter().map(|l| l.0).fold(0.0, f32::max));
        peak_trauma = peak_trauma.max(gpu.world().get::<CameraShake>(camera).unwrap().trauma);
        let done = gpu
            .world_mut()
            .query::<&VfxPlayer>()
            .iter(gpu.world())
            .all(VfxPlayer::is_finished);
        if done {
            finished = true;
            break;
        }
    }
    assert!(finished, "the effect finished");
    let seen = &gpu.world().resource::<Seen>().0;
    assert_eq!(
        seen.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["Boom"],
        "the event fired once"
    );
    assert!(
        (seen[0].time - 0.2).abs() < 2.0 * DT,
        "at its time: {}",
        seen[0].time
    );
    assert!(
        peak_light > 450.0,
        "the light followed its curve: {peak_light}"
    );
    assert!(peak_trauma > 0.5, "the camera was shaken: {peak_trauma}");
    // Finished: the light went back to the pool, hidden.
    gpu.update_n(3);
    assert!(
        lights(gpu).iter().all(|l| l.2),
        "the light is hidden: {:?}",
        lights(gpu)
    );
}

fn running_after_play(gpu: &mut GpuTestContext, vfx: &Handle<Vfx>) {
    play(gpu, vfx, Vec3::new(0.0, 0.0, -5.0));
    running(gpu, "steady");
}

#[derive(Clone)]
struct SceneParams {
    color: LinearRgba,
}

impl VfxParams for SceneParams {
    fn named(&self) -> Vec<(&'static str, ParamValue)> {
        vec![("color", self.color.into())]
    }
}

#[prism_test]
fn parameters_reach_the_slots_the_tracks_and_the_module(gpu: &mut GpuTestContext) {
    setup(gpu);
    let p = probe(gpu, 0.0);
    let vfx = add_vfx(
        gpu,
        Vfx::new()
            .duration(10.0)
            .param("color", LinearRgba::RED)
            .param("scale", 3.0f32)
            .emitter(
                "probe",
                VfxEmitter::new(
                    Emitter::new(p)
                        .budget(64 * 4)
                        .spawn(Spawn::burst(4))
                        .max_lifetime(60.0)
                        .with_stats(),
                )
                .bind("bias", "scale"),
            )
            .track(
                LightTrack::new(ParticleCurve::constant(100.0))
                    .duration(5.0)
                    .color_param("color")
                    .intensity_param("scale"),
            ),
    );
    // Two players of one Vfx: the default color and its own.
    let blue = LinearRgba::new(0.0, 0.5, 1.0, 1.0);
    play(gpu, &vfx, Vec3::ZERO);
    gpu.world_mut().spawn((
        // The typed struct (`VfxParams`) instead of `with_param("color", ..)`.
        VfxPlayer::new(vfx.clone()).with_params_of(SceneParams { color: blue }),
        Transform::from_xyz(1.0, 0.0, 0.0),
    ));
    running(gpu, "probe");
    gpu.update_n(20);
    // The slots: each instance's first vec4 is its color, so the velocities say who had which.
    let alive = particles(gpu, "probe");
    assert_eq!(alive.len(), 8, "two bursts of four");
    let reds = alive
        .iter()
        .filter(|p| p.vel.abs_diff_eq(Vec3::new(1.0, 0.0, 0.0), 1e-6))
        .count();
    let blues = alive
        .iter()
        .filter(|p| p.vel.abs_diff_eq(Vec3::new(0.0, 0.5, 1.0), 1e-6))
        .count();
    assert_eq!(
        (reds, blues),
        (4, 4),
        "{:?}",
        alive.iter().map(|p| p.vel).collect::<Vec<_>>()
    );
    // Set-level binding: the module's `bias` follows `scale` (life = 50 + bias).
    assert!(
        alive.iter().all(|p| (p.life - 53.0).abs() < 1e-4),
        "{:?}",
        alive[0]
    );
    let id = {
        let v = gpu.world().resource::<Assets<Vfx>>().get(&vfx).unwrap();
        v.emitters()
            .next()
            .unwrap()
            .1
            .emitter()
            .module()
            .id()
            .typed::<Probe>()
    };
    assert_eq!(
        gpu.world()
            .resource::<Assets<Probe>>()
            .get(id)
            .unwrap()
            .bias,
        3.0
    );
    // The tracks read the player's own values: two lights, red and blue, each `scale` times 100.
    let l = lights(gpu);
    assert_eq!(l.len(), 2, "{l:?}");
    let mut colors: Vec<LinearRgba> = l.iter().map(|l| l.1.to_linear()).collect();
    colors.sort_by(|a, b| a.red.total_cmp(&b.red));
    assert!(colors[0].blue > 0.9 && colors[1].red > 0.9, "{colors:?}");
    assert!(l.iter().all(|l| (l.0 - 300.0).abs() < 1e-3), "{l:?}");
    // Setting it for the whole Vfx rewrites the module (no pipeline rebuild: a uniform write).
    gpu.world_mut()
        .resource_mut::<VfxSetParams>()
        .set(&vfx, "scale", 7.0f32);
    gpu.update_n(2);
    assert_eq!(
        gpu.world()
            .resource::<Assets<Probe>>()
            .get(id)
            .unwrap()
            .bias,
        7.0
    );
    // A parameter the Vfx does not have, or of the wrong type, is ignored (and reported).
    gpu.world_mut().spawn((
        VfxPlayer::new(vfx.clone())
            .with_param("colour", blue)
            .with_param("scale", Vec3::ONE),
        Transform::default(),
    ));
    gpu.update_n(3);
}

/// A module `#[param]` bound to a Vfx parameter is per player through `<field>_for(in.instance)`
/// (prism-9g0.46), while `params.<field>` stays the set-level value.
#[prism_test]
fn a_bound_param_is_per_player_through_the_generated_function(gpu: &mut GpuTestContext) {
    setup(gpu);
    let p = probe(gpu, 0.0);
    let vfx = add_vfx(
        gpu,
        Vfx::new().duration(10.0).param("scale", 3.0f32).emitter(
            "probe",
            VfxEmitter::new(
                Emitter::new(p)
                    .budget(64 * 4)
                    .spawn(Spawn::burst(4))
                    .max_lifetime(60.0)
                    .with_stats(),
            )
            .bind("bias", "scale"),
        ),
    );
    // Two players of one Vfx, with their own values of `scale`, and one with the default.
    for (x, scale) in [(0.0, Some(2.0f32)), (1.0, Some(7.0)), (2.0, None)] {
        let mut player = VfxPlayer::new(vfx.clone());
        if let Some(s) = scale {
            player = player.with_param("scale", s);
        }
        gpu.world_mut()
            .spawn((player, Transform::from_xyz(x, 0.0, 0.0)));
    }
    running(gpu, "probe");
    gpu.update_n(20);
    let alive = particles(gpu, "probe");
    assert_eq!(alive.len(), 12, "three bursts of four");
    // The per-player value reaches the module through `bias_for` (the particles' `pos.y`): 2, 7 and
    // the default 3.
    for want in [2.0f32, 7.0, 3.0] {
        assert_eq!(
            alive
                .iter()
                .filter(|p| (p.pos.y - want).abs() < 1e-5)
                .count(),
            4,
            "four particles with {want}: {:?}",
            alive.iter().map(|p| p.pos.y).collect::<Vec<_>>()
        );
    }
    // The set-level value is still one for everybody (`params.bias`, the Vfx's default).
    assert!(
        alive.iter().all(|p| (p.life - 53.0).abs() < 1e-4),
        "{:?}",
        alive[0]
    );
}

#[prism_test]
fn quality_scales_the_spawners_and_switches_emitters(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .insert_resource(VfxQuality::from_level(QualityLevel::Low));
    let s = steady(gpu, 100.0);
    let p = probe(gpu, 0.0);
    let vfx = add_vfx(
        gpu,
        Vfx::new()
            .duration(5.0)
            .emitter(
                "core",
                Emitter::new(s)
                    .capacity(256)
                    .budget(256 * 8)
                    .spawn(Spawn::burst(100))
                    .max_lifetime(100.0)
                    .with_stats(),
            )
            .emitter(
                "extra",
                VfxEmitter::new(
                    Emitter::new(p)
                        .budget(64 * 4)
                        .spawn(Spawn::burst(10))
                        .max_lifetime(100.0)
                        .with_stats(),
                )
                .min_quality(QualityLevel::High),
            ),
    );
    play(gpu, &vfx, Vec3::ZERO);
    running(gpu, "steady");
    gpu.update_n(30);
    assert_eq!(alive_of(gpu, "steady"), 25, "a quarter of the burst at Low");
    assert_eq!(alive_of(gpu, "probe"), 0, "the High emitter is off at Low");
    // The arena was sized with the Low budget (half of 8 slices).
    let rows = {
        let t = gpu.world().resource::<ParticleTypes>();
        t.geometry(&t.types_of_module("steady")[0]).unwrap().1
    };
    assert_eq!(rows, 4, "budget_scale 0.5 at Low");
    // A settings menu: the next player plays at High.
    gpu.world_mut()
        .resource_mut::<VfxQuality>()
        .set_level(QualityLevel::High);
    play(gpu, &vfx, Vec3::ZERO);
    gpu.update_n(30);
    assert_eq!(alive_of(gpu, "steady"), 125, "25 + a whole burst");
    assert_eq!(alive_of(gpu, "probe"), 10, "the High emitter plays at High");
}

/// `budget_scale` sizes an arena when its type is created; a quality change reaches the types no
/// player is using (prism-9g0.47).
#[prism_test]
fn a_quality_change_resizes_the_arena_of_an_idle_type(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .insert_resource(VfxQuality::from_level(QualityLevel::Low));
    let s = steady(gpu, 100.0);
    let vfx = add_vfx(
        gpu,
        Vfx::new().duration(50.0).emitter(
            "core",
            Emitter::new(s)
                .capacity(256)
                .budget(256 * 8)
                .spawn(Spawn::burst(10))
                .max_lifetime(100.0)
                .with_stats(),
        ),
    );
    let rows = |gpu: &GpuTestContext| {
        let t = gpu.world().resource::<ParticleTypes>();
        t.types_of_module("steady")
            .first()
            .and_then(|ty| t.geometry(ty))
            .map(|g| g.1)
    };
    let first = play(gpu, &vfx, Vec3::ZERO);
    running(gpu, "steady");
    gpu.update_n(10);
    assert_eq!(rows(gpu), Some(4), "Low: half of 8 slices");
    // A player is still using the type: it keeps its size.
    gpu.world_mut()
        .resource_mut::<VfxQuality>()
        .set_level(QualityLevel::High);
    gpu.update_n(5);
    assert_eq!(rows(gpu), Some(4), "a type in use keeps its budget");
    // Idle: the next frame removes it, and the next play defines it at the new size.
    gpu.world_mut().despawn(first);
    gpu.update_n(5);
    assert_eq!(rows(gpu), None, "the idle type was removed");
    play(gpu, &vfx, Vec3::ZERO);
    running(gpu, "steady");
    gpu.update_n(10);
    assert_eq!(rows(gpu), Some(8), "High: the whole budget");
}

#[prism_test]
fn the_distance_lod_scales_and_culls(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 0.0, 0.0).looking_at(Vec3::NEG_Z, Vec3::Y),
    ));
    let s = steady(gpu, 100.0);
    let vfx = add_vfx(
        gpu,
        Vfx::new()
            .duration(5.0)
            .lod(Lod::new(20.0, 10.0, 0.5))
            .emitter(
                "core",
                Emitter::new(s)
                    .capacity(256)
                    .budget(256 * 4)
                    .spawn(Spawn::burst(100))
                    .max_lifetime(100.0)
                    .with_stats(),
            ),
    );
    gpu.update_n(3);
    let near = play(gpu, &vfx, Vec3::new(0.0, 0.0, -5.0));
    let mid = play(gpu, &vfx, Vec3::new(0.0, 0.0, -15.0));
    let far = play(gpu, &vfx, Vec3::new(0.0, 0.0, -50.0));
    running(gpu, "steady");
    gpu.update_n(30);
    // 100 + 75 (halfway between `reduce_from` and the cull distance: 0.75) + 0.
    assert_eq!(alive_of(gpu, "steady"), 175);
    let culled = |gpu: &GpuTestContext, e| gpu.world().get::<VfxPlayer>(e).unwrap().is_lod_culled();
    assert!(!culled(gpu, near) && !culled(gpu, mid) && culled(gpu, far));
}

/// The screen-size rule (prism-9g0.43): the same distance is on screen or not depending on the
/// camera's field of view.
#[prism_test]
fn the_screen_size_lod_follows_the_field_of_view(gpu: &mut GpuTestContext) {
    setup(gpu);
    let camera = gpu.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 0.0, 0.0).looking_at(Vec3::NEG_Z, Vec3::Y),
    ));
    let s = steady(gpu, 100.0);
    // 2 m wide: 0.97 of the screen at 5 m, 0.24 at 20 m (the rate falls), 0.08 at 60 m (off).
    let vfx = add_vfx(
        gpu,
        Vfx::new()
            .duration(5.0)
            .lod(Lod::new(1000.0, 1000.0, 0.5).with_screen_size(2.0, 0.1, 0.3))
            .emitter(
                "core",
                Emitter::new(s)
                    .capacity(256)
                    .budget(256 * 4)
                    .spawn(Spawn::burst(100))
                    .max_lifetime(100.0)
                    .with_stats(),
            ),
    );
    gpu.update_n(3);
    let near = play(gpu, &vfx, Vec3::new(0.0, 0.0, -5.0));
    let mid = play(gpu, &vfx, Vec3::new(0.0, 0.0, -20.0));
    let far = play(gpu, &vfx, Vec3::new(0.0, 0.0, -60.0));
    running(gpu, "steady");
    gpu.update_n(30);
    let culled = |gpu: &GpuTestContext, e| gpu.world().get::<VfxPlayer>(e).unwrap().is_lod_culled();
    assert!(!culled(gpu, near) && !culled(gpu, mid) && culled(gpu, far));
    // 100 + 85 (0.3 of the way down to half) + 0.
    assert_eq!(alive_of(gpu, "steady"), 185);
    // Zooming in (a narrow field of view) brings the far effect back on screen.
    gpu.world_mut()
        .entity_mut(camera)
        .insert(Projection::Perspective(PerspectiveProjection {
            fov: 0.2,
            ..default()
        }));
    gpu.update_n(3);
    assert!(!culled(gpu, far), "60 m away, zoomed in: on screen");
}

#[prism_test]
fn a_reload_keeps_live_players_unless_a_type_changed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = steady(gpu, 100.0);
    let build = |s: Handle<Steady>, rate: f32, capacity: u32| {
        Vfx::new().emitter(
            "core",
            Emitter::new(s)
                .capacity(capacity)
                .budget(1024)
                .spawn(Spawn::rate(rate))
                .max_lifetime(100.0)
                .with_stats(),
        )
    };
    let vfx = add_vfx(gpu, build(s.clone(), 60.0, 256));
    let e = play(gpu, &vfx, Vec3::ZERO);
    running(gpu, "steady");
    gpu.update_n(60);
    let t0 = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    let a0 = alive_of(gpu, "steady");
    assert!(a0 > 40, "about 60 per second: {a0}");
    // Only a spawner changed: the player keeps its clock and its particles, and spawns faster.
    *gpu.world_mut()
        .resource_mut::<Assets<Vfx>>()
        .get_mut(&vfx)
        .unwrap() = build(s.clone(), 240.0, 256);
    gpu.update_n(60);
    let t1 = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    let a1 = alive_of(gpu, "steady");
    assert!(t1 > t0 + 0.9, "the clock kept going: {t0} -> {t1}");
    assert!(
        a1 > a0 + 180,
        "four times the rate on top of what was alive: {a0} -> {a1}"
    );
    // A capacity changed: the type is rebuilt and the player starts over.
    *gpu.world_mut()
        .resource_mut::<Assets<Vfx>>()
        .get_mut(&vfx)
        .unwrap() = build(s, 60.0, 512);
    gpu.update_n(8);
    let t2 = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    assert!(t2 < t1, "started over: {t1} -> {t2}");
    gpu.update_n(30);
    assert!(alive_of(gpu, "steady") < a1, "the old particles are gone");
}

#[prism_test]
fn a_vfx_ron_loads_inherits_and_binds(gpu: &mut GpuTestContext) {
    setup(gpu);
    let blast = load_vfx(gpu, "vfx/test_blast.vfx.ron");
    let big = load_vfx(gpu, "vfx/test_blast_big.vfx.ron");
    {
        let vfxs = gpu.world().resource::<Assets<Vfx>>();
        let b = vfxs.get(&blast).unwrap();
        assert_eq!(b.declared_duration(), Some(1.0));
        assert_eq!(
            b.emitters().map(|(n, _)| n).collect::<Vec<_>>(),
            ["core", "probe"]
        );
        assert_eq!(b.params().len(), 2);
        assert_eq!(
            b.tracks().iter().map(|t| t.kind_name()).collect::<Vec<_>>(),
            ["Light", "Event", "CameraShake"]
        );
        // The child overrides a parameter, a spawner and a track's color, and keeps the rest.
        let c = vfxs.get(&big).unwrap();
        assert_eq!(c.declared_duration(), Some(1.0), "inherited");
        assert_eq!(c.params()[1].default.as_f32(), Some(5.0), "overridden");
        assert_eq!(
            c.params()[0].name,
            "color",
            "inherited, in the parent's order"
        );
        let spawn = c.emitters().next().unwrap().1.emitter().spawners()[0].clone();
        assert_eq!(spawn, Spawn::burst_at(0.0, 120));
        let Track::Light(l) = &c.tracks()[0] else {
            panic!("a light")
        };
        assert_eq!(l.color, ColorSource::Value(LinearRgba::GREEN));
        assert_eq!(
            l.intensity.sample(0.1),
            1000.0,
            "the parent's curve is kept"
        );
        let Track::Light(pl) = &b.tracks()[0] else {
            panic!("a light")
        };
        assert_eq!(pl.color, ColorSource::Param("color".into()));
    }
    play(gpu, &blast, Vec3::ZERO);
    play(gpu, &big, Vec3::new(2.0, 0.0, 0.0));
    running(gpu, "steady");
    gpu.update_n(30);
    // 40 + 120 particles of the `steady` module (the two files each made their own type).
    assert_eq!(alive_of(gpu, "steady"), 160);
    gpu.update_n(30);
    let seen = &gpu.world().resource::<Seen>().0;
    assert_eq!(
        seen.iter().filter(|e| e.name == "Boom").count(),
        2,
        "one per player"
    );
    // Bound parameters: each file's module follows its own `scale`.
    let vfxs = gpu.world().resource::<Assets<Vfx>>();
    let bias = |v: &Vfx| {
        let id = v
            .emitters()
            .nth(1)
            .unwrap()
            .1
            .emitter()
            .module()
            .id()
            .typed::<Probe>();
        gpu.world()
            .resource::<Assets<Probe>>()
            .get(id)
            .unwrap()
            .bias
    };
    assert_eq!(
        (
            bias(vfxs.get(&blast).unwrap()),
            bias(vfxs.get(&big).unwrap())
        ),
        (2.0, 5.0)
    );
}

#[prism_test]
fn errors_name_the_file_the_field_and_what_was_meant(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut fail = |path: &'static str| -> String {
        let h: Handle<Vfx> = gpu.world().resource::<AssetServer>().load(path);
        let id = h.id();
        gpu.update_until("the load to fail", 600, move |w: &mut World| {
            matches!(
                w.resource::<AssetServer>().load_state(id),
                LoadState::Failed(_)
            )
        });
        match gpu.world().resource::<AssetServer>().load_state(id) {
            LoadState::Failed(e) => e.to_string(),
            other => panic!("{path}: {other:?}"),
        }
    };
    let e = fail("vfx/bad/module_typo.vfx.ron");
    assert!(
        e.contains("module_typo.vfx.ron:4:") && e.contains("emitters.core.module.type"),
        "{e}"
    );
    assert!(
        e.contains("`stedy`") && e.contains("did you mean `steady`"),
        "{e}"
    );
    let e = fail("vfx/bad/field_typo.vfx.ron");
    assert!(
        e.contains("emitters.core.module.params.lif") && e.contains("did you mean `life`"),
        "{e}"
    );
    let e = fail("vfx/bad/param_ref.vfx.ron");
    assert!(
        e.contains("tracks.flash.color")
            && e.contains("`colour`")
            && e.contains("did you mean `color`"),
        "{e}"
    );
    let e = fail("vfx/bad/cycle_a.vfx.ron");
    assert!(e.contains("cycle") && e.contains("cycle_b.vfx.ron"), "{e}");
    // The error is in the parent's file: the message says so.
    let e = fail("vfx/bad/child_of_typo.vfx.ron");
    assert!(e.contains("field_typo.vfx.ron:4:"), "{e}");
    let e = fail("vfx/bad/syntax.vfx.ron");
    assert!(e.contains("syntax.vfx.ron:5:"), "{e}");
}

#[prism_test]
fn editing_a_vfx_ron_applies_without_a_respawn(gpu: &mut GpuTestContext) {
    setup(gpu);
    // A private copy of the file in the assets, rewritten by the test.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vfx");
    let file = dir.join("tmp_hot_reload.vfx.ron");
    let text = |rate: f32, light: &str| {
        format!(
            r#"(
    emitters: {{
        "core": (
            module: (type: "steady", params: (life: 100.0)),
            capacity: 256, budget: 1024, max_lifetime: 100.0, stats: true,
            spawn: [Rate(per_second: {rate})],
        ),
    }},
    tracks: {{ "flash": Light(intensity: Constant(100.0), duration: 60.0, color: {light}) }},
)"#
        )
    };
    std::fs::write(&file, text(60.0, "Rgba(1.0, 0.0, 0.0, 1.0)")).unwrap();
    let _cleanup = scopeguard(file.clone());
    let vfx = load_vfx(gpu, "vfx/tmp_hot_reload.vfx.ron");
    let e = play(gpu, &vfx, Vec3::ZERO);
    running(gpu, "steady");
    gpu.update_n(60);
    let (t0, a0) = (
        gpu.world().get::<VfxPlayer>(e).unwrap().time(),
        alive_of(gpu, "steady"),
    );
    assert!(lights(gpu)[0].1.to_linear().red > 0.9);
    // Edit the file: twice the rate and a green light.
    std::fs::write(&file, text(120.0, "Rgba(0.0, 1.0, 0.0, 1.0)")).unwrap();
    gpu.world()
        .resource::<AssetServer>()
        .reload("vfx/tmp_hot_reload.vfx.ron");
    gpu.update_n(90);
    let (t1, a1) = (
        gpu.world().get::<VfxPlayer>(e).unwrap().time(),
        alive_of(gpu, "steady"),
    );
    assert!(t1 > t0 + 1.0, "the player was not restarted: {t0} -> {t1}");
    assert!(
        a1 > a0 + 150,
        "the new rate applies on top of the live particles: {a0} -> {a1}"
    );
    assert!(
        lights(gpu)[0].1.to_linear().green > 0.9,
        "the track changed: {:?}",
        lights(gpu)
    );
}

/// Removes the file when dropped.
struct Remove(std::path::PathBuf);
impl Drop for Remove {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn scopeguard(p: std::path::PathBuf) -> Remove {
    Remove(p)
}
