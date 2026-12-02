//! Colliders, response, events and collision sub-emitters in `.vfx.ron` (V5, prism-9g0.48): a rain
//! of `world_probe` particles falls on the world's ground plane, kills itself there, reports each
//! hit as a typed event and spawns splashes where it hit; errors name the file and field; and an
//! edit of the file applies to the live types.

use std::time::Duration;

use bevy::asset::LoadState;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::{ParticleCollider, ParticleEvent};
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;

#[prism_gpu::gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct HitEvent {
    speed: f32,
    collider: u32,
    kind: u32,
    killed: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(
    shader = "vfx/world_probe.wesl",
    capacity = 256,
    collide = Colliders,
    fields,
    on_collide,
    on_death,
    events(HitEvent, capacity = 256)
)]
struct WorldProbe {
    #[param]
    gravity: f32,
    #[param]
    speed: f32,
    #[param]
    spread: f32,
    #[param]
    life: f32,
    #[param]
    shorten: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/probe_child.wesl", capacity = 256)]
struct ProbeChild {
    #[param]
    unused: f32,
}

const DT: f32 = 1.0 / 60.0;

#[derive(Resource, Default)]
struct Seen(Vec<ParticleEvent<HitEvent>>);

fn collect(mut r: MessageReader<ParticleEvent<HitEvent>>, mut seen: ResMut<Seen>) {
    seen.0.extend(r.read().cloned());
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
        .add_vfx_module_data::<WorldProbe>()
        .add_vfx_module_data::<ProbeChild>()
        .init_resource::<Seen>()
        .add_systems(Update, collect);
    gpu.set_frame_budget(6000);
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

fn counters_of(gpu: &GpuTestContext, module: &str) -> prism_particles::TypeCounters {
    let t = gpu.world().resource::<ParticleTypes>();
    let ty = t.types_of_module(module)[0];
    t.counters(&ty).expect("counters")
}

#[prism_test]
fn a_vfx_ron_collides_reports_events_and_splashes(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let vfx = load_vfx(gpu, "vfx/test_world.vfx.ron");
    play(gpu, &vfx, Vec3::new(0.0, 3.0, 0.0));
    gpu.update_until("the types to run", 2400, |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        d.types
            .iter()
            .any(|t| t.name.contains("world_probe") && t.dispatches > 0)
            && d.types
                .iter()
                .any(|t| t.name.contains("probe_child") && t.dispatches > 0)
    });
    gpu.update_n(150);
    let rain = counters_of(gpu, "world_probe");
    let splash = counters_of(gpu, "probe_child");
    let seen = gpu.world().resource::<Seen>().0.clone();
    let hits = seen.iter().filter(|e| e.payload.kind == 1).count();
    println!(
        "rain: born {}, {} collisions; splash born {}; events {} ({hits} hits)",
        rain.born,
        rain.collisions,
        splash.born,
        seen.len()
    );
    assert_eq!(rain.born, 20);
    assert_eq!(
        rain.collisions, 20,
        "every drop hit the ground once (kill response)"
    );
    assert_eq!(splash.born, 40, "two splash particles per hit");
    assert_eq!(hits, 20, "one typed event per hit reached Bevy");
    assert!(
        seen.iter()
            .filter(|e| e.payload.kind == 1)
            .all(|e| e.position.y.abs() < 0.1 && e.payload.speed > 5.0)
    );
}

#[prism_test]
fn errors_name_the_file_the_field_and_the_missing_attribute(gpu: &mut GpuTestContext) {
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
    let e = fail("vfx/bad/collide_missing.vfx.ron");
    assert!(
        e.contains("collide_missing.vfx.ron:6:")
            && e.contains("emitters.rain.collide[0]")
            && e.contains("collide = Depth"),
        "{e}"
    );
    let e = fail("vfx/bad/event_typo.vfx.ron");
    assert!(
        e.contains("emitters.rain.events[0]") && e.contains("`HitEvent`, not `HitEvnt`"),
        "{e}"
    );
}

#[prism_test]
fn editing_the_response_and_the_events_applies_to_the_live_type(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vfx");
    let file = dir.join("tmp_world_reload.vfx.ron");
    // Bouncy rain that keeps hitting the ground and reporting it, or (after the edit) the same
    // rain with its events turned off.
    let text = |events: &str| {
        format!(
            r#"(
    emitters: {{
        "rain": (
            module: (type: "world_probe", params: (gravity: 9.8, speed: 0.0, spread: 0.05, life: 1000.0, shorten: 1000.0)),
            capacity: 64, budget: 64, max_lifetime: 1000.0, stats: true,
            spawn: [Burst(at: 0.0, count: 20)],
            collide: [Colliders],
            response: (bounce: 0.9, friction: 0.0, event_speed: 0.3),
            events: {events},
        ),
    }},
)"#
        )
    };
    std::fs::write(&file, text(r#"["HitEvent"]"#)).unwrap();
    let _cleanup = Remove(file.clone());
    let vfx = load_vfx(gpu, "vfx/tmp_world_reload.vfx.ron");
    let e = play(gpu, &vfx, Vec3::new(0.0, 2.0, 0.0));
    gpu.update_until("the type to run", 2400, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .types
            .iter()
            .any(|t| t.name.contains("world_probe") && t.dispatches > 0)
    });
    gpu.update_n(120);
    let before = gpu.world().resource::<Seen>().0.len();
    assert!(before >= 40, "bouncing rain reports its hits: {before}");
    // Turn the events off in the file: no new event after the readbacks in flight arrive.
    std::fs::write(&file, text("[]")).unwrap();
    gpu.world()
        .resource::<AssetServer>()
        .reload("vfx/tmp_world_reload.vfx.ron");
    gpu.update_n(30);
    let t_edit = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    let mid = gpu.world().resource::<Seen>().0.len();
    let hits_mid = counters_of(gpu, "world_probe").collisions;
    gpu.update_n(120);
    let after = gpu.world().resource::<Seen>().0.len();
    let t_end = gpu.world().get::<VfxPlayer>(e).unwrap().time();
    println!("events: {before} before the edit, {mid} when it landed, {after} 2 s later");
    assert!(
        t_end > t_edit && t_edit > 1.0,
        "the player kept playing, it was not restarted"
    );
    assert_eq!(after, mid, "no typed event after the edit landed");
    assert!(
        counters_of(gpu, "world_probe").collisions > hits_mid,
        "the rain kept hitting the ground: only its events were turned off"
    );
    let live = counters_of(gpu, "world_probe");
    assert_eq!(live.born, 20, "the particles were kept");
}

/// Removes the file when dropped.
struct Remove(std::path::PathBuf);
impl Drop for Remove {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
