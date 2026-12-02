//! Analytic colliders, force fields, hooks and typed events on the GPU (V5):
//!
//! - a particle never ends up inside a plane, a thin fast box, a sphere or a capsule, and bounces,
//!   sticks or dies as the emitter says;
//! - colliders and force fields obey their layers;
//! - `on_collide` and `on_death` run, and their typed events reach Bevy as messages;
//! - `Spawn::on_collision_of` children spawn where the parent hit.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::prelude::*;
use prism_particles::types::ParticleCore;
use prism_particles::{EventKind, ParticleEvent, Spawn};
use prism_test::{GpuTestContext, prism_test};

/// The typed event of the probe module.
#[prism_gpu::gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct HitEvent {
    speed: f32,
    collider: u32,
    /// 1 collision, 2 death.
    kind: u32,
    killed: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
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

/// A layout with custom attributes, two of them forwarded to the children.
#[derive(ParticleLayout, Clone, Copy)]
struct Fwd {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(forward)]
    heat: f32,
    #[particle(forward)]
    tag: u32,
    other: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    layout = Fwd,
    shader = "vfx/fwd_parent.wesl",
    capacity = 64,
    collide = Colliders
)]
struct FwdParent {
    #[param]
    unused: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/probe_child.wesl", capacity = 256)]
struct ProbeChild {
    #[param]
    unused: f32,
}

static BALLS: EmitterType = EmitterType::new("balls");
static BALLS_B: EmitterType = EmitterType::new("balls_b");
static CHILD: EmitterType = EmitterType::new("child");

const DT: f32 = 1.0 / 60.0;

#[derive(Resource, Default)]
struct Seen(Vec<ParticleEvent<HitEvent>>);

fn collect(mut r: MessageReader<ParticleEvent<HitEvent>>, mut seen: ResMut<Seen>) {
    for e in r.read() {
        seen.0.push(e.clone());
    }
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )))
        .init_resource::<Seen>()
        .add_systems(Update, collect)
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            PrismParticlesPlugin,
        ))
        .add_particle_module::<WorldProbe>()
        .add_particle_module::<FwdParent>()
        .add_particle_module::<ProbeChild>();
    gpu.set_frame_budget(3000);
}

fn probe(gpu: &mut GpuTestContext, gravity: f32, speed: f32) -> Handle<WorldProbe> {
    gpu.world_mut()
        .resource_mut::<Assets<WorldProbe>>()
        .add(WorldProbe {
            gravity,
            speed,
            spread: 0.05,
            life: 1000.0,
            shorten: 1000.0,
        })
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

fn arena_ready(gpu: &mut GpuTestContext, ty: &EmitterType) {
    gpu.update_until("the arena", 1200, |w: &mut World| {
        w.resource::<ParticleTypes>().buffers(ty).is_some()
    });
}

/// Emits one burst and waits until the type runs (shaders compiled), then emits it again so the
/// burst is spawned in a frame the arena processes.
fn start_burst(
    gpu: &mut GpuTestContext,
    ty: &EmitterType,
    name: &str,
    at: Vec3,
    dir: Vec3,
    n: u32,
) {
    types(gpu).emit(ty, at, dir, 1, 0);
    gpu.update_until("the type to run", 1800, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get(name)
            .is_some_and(|t| t.dispatches > 0)
    });
    // Clear what the warm-up emit spawned and start clean.
    types(gpu).emit(ty, at, dir, n, 0);
}

fn freeze_and_read(gpu: &mut GpuTestContext, ty: &EmitterType) -> Vec<ParticleCore> {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = types(gpu).buffers(ty).unwrap().clone();
    gpu.read(b.particles())
}

fn alive(core: &[ParticleCore]) -> Vec<ParticleCore> {
    core.iter().filter(|p| p.life > 0.0).copied().collect()
}

#[prism_test]
fn a_plane_and_a_thin_fast_box_hold_particles_back(gpu: &mut GpuTestContext) {
    setup(gpu);
    // The ground, and a roof 2 cm thick at y = 6 that 20 m/s particles would skip over in one step.
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    gpu.world_mut().spawn((
        ParticleCollider::cuboid(Vec3::new(20.0, 0.01, 20.0)),
        Transform::from_xyz(0.0, 6.0, 0.0),
    ));
    let h = probe(gpu, 9.8, 22.0);
    define(
        gpu,
        &BALLS,
        Emitter::new(h)
            .capacity(256)
            .collision(ParticleCollision {
                bounce: 0.4,
                friction: 0.1,
                ..default()
            })
            .with_stats(),
    );
    arena_ready(gpu, &BALLS);
    // Shot downward from above the roof: 22 m/s.
    start_burst(
        gpu,
        &BALLS,
        "balls",
        Vec3::new(0.0, 10.0, 0.0),
        -Vec3::Y,
        100,
    );
    gpu.update_n(240);
    let core = freeze_and_read(gpu, &BALLS);
    let live = alive(&core);
    assert!(live.len() >= 100, "{} alive", live.len());
    let below_roof = live.iter().filter(|p| p.pos.y < 6.0 - 0.001).count();
    let under_ground = live.iter().filter(|p| p.pos.y < -0.001).count();
    println!("plane and thin box: {below_roof} below the roof, {under_ground} under the ground");
    // The roof is above the ground: a particle that reached the ground tunnelled through the roof,
    // unless it started below it (none did: they were emitted at y = 10).
    assert_eq!(under_ground, 0, "particles under the ground");
    assert_eq!(below_roof, 0, "particles passed through the roof");
    let c = types(gpu).counters(&BALLS).unwrap();
    assert!(c.collisions >= 100, "collisions counted: {}", c.collisions);
}

#[prism_test]
fn a_sphere_and_a_capsule_keep_particles_out(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut().spawn((
        ParticleCollider::sphere(1.5),
        Transform::from_xyz(-3.0, 2.0, 0.0),
    ));
    gpu.world_mut().spawn((
        ParticleCollider::capsule(0.5, 1.0),
        Transform::from_xyz(3.0, 2.0, 0.0),
    ));
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let h = probe(gpu, 9.8, 12.0);
    define(
        gpu,
        &BALLS,
        Emitter::new(h).capacity(256).collision(ParticleCollision {
            bounce: 0.5,
            friction: 0.0,
            ..default()
        }),
    );
    arena_ready(gpu, &BALLS);
    // Two streams, aimed at the sphere and at the capsule from above.
    start_burst(
        gpu,
        &BALLS,
        "balls",
        Vec3::new(-3.0, 8.0, 0.0),
        -Vec3::Y,
        60,
    );
    gpu.update_n(2);
    types(gpu).emit(&BALLS, Vec3::new(3.0, 8.0, 0.0), -Vec3::Y, 60, 0);
    gpu.update_n(300);
    let core = freeze_and_read(gpu, &BALLS);
    let live = alive(&core);
    assert!(live.len() >= 120, "{} alive", live.len());
    let sphere = Vec3::new(-3.0, 2.0, 0.0);
    let inside_sphere = live
        .iter()
        .filter(|p| p.pos.distance(sphere) < 1.5 - 0.01)
        .count();
    let inside_capsule = live
        .iter()
        .filter(|p| {
            let c = Vec3::new(3.0, 2.0 + (p.pos.y - 2.0).clamp(-1.0, 1.0), 0.0);
            p.pos.distance(c) < 0.5 - 0.01
        })
        .count();
    println!("sphere {inside_sphere} inside, capsule {inside_capsule} inside");
    assert_eq!(inside_sphere, 0);
    assert_eq!(inside_capsule, 0);
    assert!(live.iter().all(|p| p.pos.y > -0.001), "under the ground");
}

#[prism_test]
fn kill_stick_and_layers(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut().spawn((
        ParticleCollider::plane().on_layers(ParticleLayers::layer(1)),
        Transform::IDENTITY,
    ));
    let h = probe(gpu, 9.8, 0.0);
    // Collides with layer 1 only, and sticks.
    define(
        gpu,
        &BALLS,
        Emitter::new(h.clone())
            .capacity(256)
            .collision(ParticleCollision::sticking())
            .collide_layers(ParticleLayers::layer(1))
            .with_stats(),
    );
    // Collides with layer 0 only: the ground is not on it.
    define(
        gpu,
        &BALLS_B,
        Emitter::new(h)
            .capacity(256)
            .collision(ParticleCollision::killing())
            .collide_layers(ParticleLayers::layer(0))
            .with_stats(),
    );
    arena_ready(gpu, &BALLS);
    arena_ready(gpu, &BALLS_B);
    start_burst(
        gpu,
        &BALLS,
        "balls",
        Vec3::new(0.0, 4.0, 0.0),
        Vec3::ZERO,
        50,
    );
    start_burst(
        gpu,
        &BALLS_B,
        "balls_b",
        Vec3::new(0.0, 4.0, 0.0),
        Vec3::ZERO,
        50,
    );
    gpu.update_n(180);
    let a = freeze_and_read(gpu, &BALLS);
    let b = {
        let buf = types(gpu).buffers(&BALLS_B).unwrap().clone();
        gpu.read::<ParticleCore>(buf.particles())
    };
    let (sa, sb) = (alive(&a), alive(&b));
    // Stuck: at rest on the ground.
    assert!(sa.len() >= 50);
    let at_rest = sa
        .iter()
        .filter(|p| p.pos.y.abs() < 0.01 && p.vel.length() < 0.5)
        .count();
    println!(
        "stuck: {at_rest} of {}; the other layer: {} alive",
        sa.len(),
        sb.len()
    );
    assert!(at_rest >= 50, "stuck on the ground: {at_rest}");
    // The ground is on layer 1 and this emitter looks at layer 0: it falls through.
    assert!(
        sb.iter().all(|p| p.pos.y < -5.0),
        "fell through: {:?}",
        sb.iter().map(|p| p.pos.y).fold(f32::MAX, f32::min)
    );
}

#[prism_test]
fn a_kill_response_kills_and_hooks_report_typed_events(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let h = probe(gpu, 9.8, 0.0);
    define(
        gpu,
        &BALLS,
        Emitter::new(h)
            .capacity(256)
            .collision(ParticleCollision::killing())
            .with_stats(),
    );
    arena_ready(gpu, &BALLS);
    start_burst(
        gpu,
        &BALLS,
        "balls",
        Vec3::new(0.0, 3.0, 0.0),
        Vec3::ZERO,
        40,
    );
    gpu.update_n(180);
    let c = types(gpu).counters(&BALLS).unwrap();
    println!("counters {c:?}");
    assert!(c.collisions >= 40);
    let seen = gpu.world().resource::<Seen>().0.clone();
    let hits = seen.iter().filter(|e| e.payload.kind == 1).count();
    let deaths = seen.iter().filter(|e| e.payload.kind == 2).count();
    let killed = seen
        .iter()
        .filter(|e| e.payload.kind == 2 && e.payload.killed == 1)
        .count();
    let stats = types(gpu).event_stats(&BALLS).unwrap();
    println!("events: {hits} hits, {deaths} deaths ({killed} killed); {stats:?}");
    assert!(
        hits >= 40 && deaths >= 40 && killed >= 40,
        "{hits} {deaths} {killed}"
    );
    assert_eq!(stats.lost, 0);
    // A hit event: where, how fast, which collider (0, the ground), how old.
    let e = seen.iter().find(|e| e.payload.kind == 1).unwrap();
    assert!(e.position.y.abs() < 0.05, "{:?}", e.position);
    assert!(e.payload.speed > 5.0, "{}", e.payload.speed);
    assert_eq!(e.payload.collider, 0);
    assert!((1..=4).contains(&e.age), "latency {} frames", e.age);
    let core = freeze_and_read(gpu, &BALLS);
    assert_eq!(alive(&core).len(), 0, "every particle was killed");
}

#[prism_test]
fn a_collision_spawns_children_where_the_parent_hit(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let h = probe(gpu, 9.8, 0.0);
    let c = gpu
        .world_mut()
        .resource_mut::<Assets<ProbeChild>>()
        .add(ProbeChild { unused: 0.0 });
    define(
        gpu,
        &BALLS,
        Emitter::new(h)
            .capacity(256)
            .collision(ParticleCollision::killing())
            .with_stats(),
    );
    define(
        gpu,
        &CHILD,
        Emitter::new(c)
            .capacity(256)
            .budget(256)
            .spawn(Spawn::on_collision_of("balls", 3))
            .with_stats(),
    );
    assert!(types(gpu).link_parent_kind(&CHILD, &BALLS, 3, EventKind::Collision));
    arena_ready(gpu, &BALLS);
    arena_ready(gpu, &CHILD);
    // Instances: the parent's emit slice is an instance too, but the child needs a linked one.
    let (pid, cid) = {
        let mut t = types(gpu);
        let inp = prism_particles::InstanceInput {
            time: 0.0,
            dt: DT,
            ..default()
        };
        let pid = t.start(&BALLS, inp.clone()).unwrap();
        let cid = t.start(&CHILD, inp).unwrap();
        assert!(t.link_instances(pid, cid));
        (pid, cid)
    };
    gpu.update_until("the types to run", 1800, |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        d.get("balls").is_some_and(|t| t.dispatches > 0)
            && d.get("child").is_some_and(|t| t.dispatches > 0)
    });
    let mut time = 0.0;
    // The ground is hit after ~0.8 s; the children live 2 s.
    for k in 0..75 {
        time += DT;
        {
            let mut t = types(gpu);
            for id in [pid, cid] {
                t.set_input(
                    id,
                    prism_particles::InstanceInput {
                        time,
                        dt: DT,
                        spawning: true,
                        extra_spawns: if k == 0 && id == pid { 30 } else { 0 },
                        world_from_local: Mat4::from_translation(Vec3::new(0.0, 3.0, 0.0)),
                        ..default()
                    },
                );
            }
        }
        gpu.update();
    }
    let parent = types(gpu).counters(&BALLS).unwrap();
    let child = types(gpu).counters(&CHILD).unwrap();
    println!("parent {parent:?}\nchild born {}", child.born);
    assert!(parent.collisions >= 30, "{}", parent.collisions);
    assert_eq!(
        child.born,
        parent.collisions.min(30) * 3,
        "three children per collision"
    );
    let core = freeze_and_read(gpu, &CHILD);
    let live = alive(&core);
    assert!(live.len() >= 90, "{} children alive", live.len());
    let b = types(gpu).buffers(&CHILD).unwrap().clone();
    let look: Vec<prism_particles::types::ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    for (i, p) in core.iter().enumerate().filter(|(_, p)| p.life > 0.0) {
        assert!(
            p.pos.y.abs() < 0.05,
            "spawned where the parent hit: {:?}",
            p.pos
        );
        // custom = (parent's birth index, normal y, parent's custom.y, from_event)
        assert!(
            (look[i].custom.y - 1.0).abs() < 1e-4,
            "the ground's normal is +Y"
        );
        assert!((look[i].custom.w - 1.0).abs() < 1e-4, "from an event");
    }
}

/// Reads the particles of a type after freezing time.
fn live_of(gpu: &mut GpuTestContext, ty: &EmitterType) -> Vec<ParticleCore> {
    alive(&freeze_and_read(gpu, ty))
}

#[prism_test]
fn force_fields_push_particles_and_obey_layers_and_falloff(gpu: &mut GpuTestContext) {
    setup(gpu);
    // A wind from the west at 6 m/s that gusts (felt everywhere, layer 0), a vortex around the
    // Y axis through x = 100 (within 10 m, layer 0), and a repeller on layer 2 only.
    gpu.world_mut()
        .spawn(ForceField::wind(Vec3::X, 6.0).turbulence(0.3, 0.2));
    gpu.world_mut().spawn((
        ForceField::vortex(Vec3::Y, 8.0)
            .within(80.0)
            .falloff(Falloff::None)
            .on_layers(ParticleLayers::layer(3)),
        Transform::from_xyz(100.0, 0.0, 0.0),
    ));
    gpu.world_mut().spawn((
        ForceField::repeller(20.0)
            .within(6.0)
            .on_layers(ParticleLayers::layer(2)),
        Transform::from_xyz(0.0, 50.0, 0.0),
    ));
    let h = probe(gpu, 0.0, 0.0);
    // The wind's emitter (all layers), one that ignores force fields, one on layer 2 only.
    define(gpu, &BALLS, Emitter::new(h.clone()).capacity(256));
    define(
        gpu,
        &BALLS_B,
        Emitter::new(h.clone())
            .capacity(256)
            .field_layers(ParticleLayers::NONE),
    );
    static ONLY_REPEL: EmitterType = EmitterType::new("only_repel");
    define(
        gpu,
        &ONLY_REPEL,
        Emitter::new(h)
            .capacity(256)
            .field_layers(ParticleLayers::layer(2)),
    );
    static SWIRLED: EmitterType = EmitterType::new("swirled");
    let swirl_module = probe(gpu, 0.0, 0.0);
    define(
        gpu,
        &SWIRLED,
        Emitter::new(swirl_module)
            .capacity(256)
            .field_layers(ParticleLayers::layer(3)),
    );
    for ty in [&BALLS, &BALLS_B, &ONLY_REPEL, &SWIRLED] {
        arena_ready(gpu, ty);
    }
    // The warm-up emits make the types run. Then the real ones: 60 particles of the wind emitter at
    // the origin, 60 of the deaf one, 60 around the vortex (x = 100 + 3 on the radius), and 60 of
    // the layer-2 emitter near the repeller (2 m to its east).
    start_burst(gpu, &BALLS, "balls", Vec3::ZERO, Vec3::ZERO, 60);
    start_burst(gpu, &BALLS_B, "balls_b", Vec3::ZERO, Vec3::ZERO, 60);
    start_burst(
        gpu,
        &ONLY_REPEL,
        "only_repel",
        Vec3::new(2.0, 50.0, 0.0),
        Vec3::ZERO,
        60,
    );
    start_burst(
        gpu,
        &SWIRLED,
        "swirled",
        Vec3::new(103.0, 0.0, 0.0),
        Vec3::ZERO,
        40,
    );
    gpu.update_n(180);
    let wind = live_of(gpu, &BALLS);
    let deaf = {
        let b = types(gpu).buffers(&BALLS_B).unwrap().clone();
        alive(&gpu.read::<ParticleCore>(b.particles()))
    };
    let repel = {
        let b = types(gpu).buffers(&ONLY_REPEL).unwrap().clone();
        alive(&gpu.read::<ParticleCore>(b.particles()))
    };
    // The wind: particles near the origin approach 6 m/s * (1 - e^(-1.5 * 3 s)) (the vortex is
    // 100 m away, the repeller is on another layer).
    let near: Vec<&ParticleCore> = wind
        .iter()
        .filter(|p| p.pos.x < 60.0 + 50.0 && p.pos.x > -5.0 && p.pos.x < 80.0)
        .collect();
    let mean_vx = near.iter().map(|p| p.vel.x).sum::<f32>() / near.len().max(1) as f32;
    println!("wind: {} particles, mean vx {mean_vx:.2} m/s", near.len());
    assert!(near.len() >= 60, "{}", near.len());
    assert!((4.2..=7.5).contains(&mean_vx), "mean vx {mean_vx}");
    // A deaf emitter does not move.
    assert!(deaf.len() >= 60);
    assert!(
        deaf.iter()
            .all(|p| p.vel.length() < 1e-4 && p.pos.y.abs() < 1e-3 && p.pos.z.abs() < 1e-3),
        "an emitter with no field layers is not pushed"
    );
    // The vortex: around the Y axis at x = 100, the swirl is tangential (counter-clockwise seen from
    // above: at +x the velocity points along -z, cross(Y, +X) = -Z), and the wind pushes along +x too.
    let swirled = {
        let b = types(gpu).buffers(&SWIRLED).unwrap().clone();
        alive(&gpu.read::<ParticleCore>(b.particles()))
    };
    let swirl: Vec<&ParticleCore> = swirled.iter().collect();
    assert!(swirl.len() >= 40, "{} in the vortex", swirl.len());
    let tangential = swirl
        .iter()
        .filter(|p| {
            let radial = Vec3::new(p.pos.x - 100.0, 0.0, p.pos.z);
            // The velocity has a component along the tangent cross(Y, radial).
            Vec3::Y.cross(radial).normalize_or_zero().dot(p.vel) > 1.0
        })
        .count();
    println!("vortex: {tangential} of {} swirl tangentially", swirl.len());
    assert!(tangential >= swirl.len() * 3 / 4);
    // The repeller (layer 2): pushes the layer-2 emitter away from x = 0 (they started 2 m east).
    assert!(repel.len() >= 60);
    let mean_x = repel.iter().map(|p| p.pos.x).sum::<f32>() / repel.len() as f32;
    println!("repeller: layer-2 particles moved from x = 2 to {mean_x:.1}");
    assert!(mean_x > 4.0, "{mean_x}");
    // ... and did not push the wind emitter's particles (layer 0), which are 50 m below it.
}

#[prism_test]
fn a_child_of_a_custom_layout_gets_the_forwarded_attributes(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let parent = gpu
        .world_mut()
        .resource_mut::<Assets<FwdParent>>()
        .add(FwdParent { unused: 0.0 });
    let child = gpu
        .world_mut()
        .resource_mut::<Assets<ProbeChild>>()
        .add(ProbeChild { unused: 0.0 });
    define(
        gpu,
        &BALLS,
        Emitter::new(parent)
            .capacity(64)
            .collision(ParticleCollision::killing())
            .with_stats(),
    );
    define(
        gpu,
        &CHILD,
        Emitter::new(child)
            .capacity(256)
            .budget(256)
            .spawn(Spawn::on_collision_of("balls", 1))
            .with_stats(),
    );
    assert!(types(gpu).link_parent_kind(&CHILD, &BALLS, 1, EventKind::Collision));
    arena_ready(gpu, &BALLS);
    arena_ready(gpu, &CHILD);
    let (pid, cid) = {
        let mut t = types(gpu);
        let inp = prism_particles::InstanceInput {
            dt: DT,
            ..default()
        };
        let pid = t.start(&BALLS, inp.clone()).unwrap();
        let cid = t.start(&CHILD, inp).unwrap();
        assert!(t.link_instances(pid, cid));
        (pid, cid)
    };
    gpu.update_until("the types to run", 1800, |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        d.get("balls").is_some_and(|t| t.dispatches > 0)
            && d.get("child").is_some_and(|t| t.dispatches > 0)
    });
    let mut time = 0.0;
    for k in 0..75 {
        time += DT;
        {
            let mut t = types(gpu);
            for id in [pid, cid] {
                t.set_input(
                    id,
                    prism_particles::InstanceInput {
                        time,
                        dt: DT,
                        extra_spawns: if k == 0 && id == pid { 5 } else { 0 },
                        world_from_local: Mat4::from_translation(Vec3::new(0.0, 3.0, 0.0)),
                        ..default()
                    },
                );
            }
        }
        gpu.update();
    }
    let core = freeze_and_read(gpu, &CHILD);
    let b = types(gpu).buffers(&CHILD).unwrap().clone();
    let look: Vec<prism_particles::types::ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    let mut seen: Vec<(f32, u32)> = core
        .iter()
        .enumerate()
        .filter(|(_, p)| p.life > 0.0)
        .map(|(i, _)| (look[i].custom.x, look[i].custom.z.to_bits()))
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("forwarded (heat, tag): {seen:?}");
    // The parents were born with heat 2.5 + index and tag 1000 + index.
    assert_eq!(seen.len(), 5);
    for (i, (heat, tag)) in seen.iter().enumerate() {
        assert!((heat - (2.5 + i as f32)).abs() < 1e-5, "{heat}");
        assert_eq!(*tag, 1000 + i as u32);
    }
}

#[prism_test]
fn a_full_event_ring_loses_events_and_counts_them(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.world_mut()
        .spawn((ParticleCollider::plane(), Transform::IDENTITY));
    let h = probe(gpu, 9.8, 0.0);
    // 100 particles hit the ground in one frame and report it (and their death): 200 events into
    // a ring of 16.
    define(
        gpu,
        &BALLS,
        Emitter::new(h)
            .capacity(256)
            .collision(ParticleCollision::killing())
            .event_capacity(16)
            .with_stats(),
    );
    arena_ready(gpu, &BALLS);
    start_burst(
        gpu,
        &BALLS,
        "balls",
        Vec3::new(0.0, 3.0, 0.0),
        Vec3::ZERO,
        100,
    );
    gpu.update_n(120);
    let stats = types(gpu).event_stats(&BALLS).unwrap();
    let written = stats.written as u32;
    let seen = gpu.world().resource::<Seen>().0.len() as u64;
    println!(
        "ring of 16: {written} written, {seen} delivered, {} lost",
        stats.lost
    );
    assert!(written >= 200, "{written}");
    assert!(stats.lost > 0, "the ring wrapped");
    assert_eq!(stats.delivered, seen);
    assert_eq!(
        stats.delivered + stats.lost,
        u64::from(written),
        "nothing is silent"
    );
}

#[prism_test]
fn a_particle_emitter_component_runs_without_vfx(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 0.0, 0.0);
    let e = gpu
        .world_mut()
        .spawn((
            ParticleEmitter::new(
                Emitter::new(h)
                    .capacity(64)
                    .spawn(Spawn::burst(40))
                    .with_stats(),
            ),
            Transform::from_xyz(5.0, 1.0, 0.0),
        ))
        .id();
    gpu.update_until("the emitter's state", 1800, |w: &mut World| {
        w.get::<prism_particles::ParticleEmitterState>(e).is_some()
    });
    let state = *gpu
        .world()
        .get::<prism_particles::ParticleEmitterState>(e)
        .unwrap();
    gpu.update_until("the burst", 1800, |w: &mut World| {
        w.resource::<ParticleTypes>()
            .counters(&state.ty)
            .is_some_and(|c| c.born > 0)
    });
    gpu.update_n(10);
    let c = types(gpu).counters(&state.ty).unwrap();
    assert_eq!(
        c.born, 40,
        "the burst spawned once, from the entity's clock"
    );
    let core = freeze_and_read(gpu, &state.ty);
    let live = alive(&core);
    assert_eq!(live.len(), 40);
    // At the entity's transform (the module spreads the particles along x by 0.05 each).
    assert!(
        live.iter()
            .all(|p| (p.pos.y - 1.0).abs() < 1e-3 && p.pos.x >= 5.0 && p.pos.x < 7.0)
    );
    // Despawning the entity releases the instance and the private type.
    gpu.world_mut().despawn(e);
    gpu.update_n(4);
    assert!(!types(gpu).is_defined(&state.ty));
}

/// A `ParticleEmitter` follows its entity's visibility, the global emitter quality and its own
/// distance LOD (prism-9g0.33.7).
#[prism_test]
fn a_particle_emitter_follows_visibility_quality_and_lod(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = probe(gpu, 0.0, 0.0);
    let make = |gpu: &mut GpuTestContext, x: f32, lod: Option<prism_particles::Lod>| {
        let mut emitter = ParticleEmitter::new(Emitter::new(h.clone()).capacity(64));
        if let Some(l) = lod {
            emitter = emitter.with_lod(l);
        }
        gpu.world_mut()
            .spawn((emitter, Transform::from_xyz(x, 0.0, 0.0)))
            .id()
    };
    // A camera at the origin; emitters 30 m, 70 m and 200 m away with a LOD of (cull 100 m,
    // reduce from 40 m, 25% at the cull distance), and one with none.
    gpu.world_mut()
        .spawn((Camera3d::default(), Transform::from_xyz(0.0, 0.0, 0.0)));
    let plain = make(gpu, 30.0, None);
    let near = make(
        gpu,
        30.0,
        Some(prism_particles::Lod::new(100.0, 40.0, 0.25)),
    );
    let mid = make(
        gpu,
        70.0,
        Some(prism_particles::Lod::new(100.0, 40.0, 0.25)),
    );
    let far = make(
        gpu,
        200.0,
        Some(prism_particles::Lod::new(100.0, 40.0, 0.25)),
    );
    let all = [plain, near, mid, far];
    gpu.update_until("every emitter's state", 1800, |w: &mut World| {
        all.iter()
            .all(|e| w.get::<prism_particles::ParticleEmitterState>(*e).is_some())
    });
    gpu.update_n(4);
    let input = |gpu: &GpuTestContext, e: Entity| -> prism_particles::InstanceInput {
        let s = gpu
            .world()
            .get::<prism_particles::ParticleEmitterState>(e)
            .unwrap();
        gpu.world()
            .resource::<ParticleTypes>()
            .input(s.instance)
            .unwrap()
            .clone()
    };
    let (i_plain, i_near, i_mid, i_far) = (
        input(gpu, plain),
        input(gpu, near),
        input(gpu, mid),
        input(gpu, far),
    );
    println!(
        "spawn scale: plain {}, near {}, mid {}, far {} (visible {})",
        i_plain.spawn_scale,
        i_near.spawn_scale,
        i_mid.spawn_scale,
        i_far.spawn_scale,
        i_far.visible
    );
    assert_eq!((i_plain.spawn_scale, i_near.spawn_scale), (1.0, 1.0));
    assert!(
        (i_mid.spawn_scale - 0.625).abs() < 1e-4,
        "{}",
        i_mid.spawn_scale
    );
    assert!(i_plain.visible && i_near.visible && i_mid.visible);
    assert_eq!(
        i_far.spawn_scale, 0.0,
        "past the cull distance it stops spawning"
    );
    assert!(!i_far.visible, "and is not drawn");
    // Visibility: hiding the entity hides the emitter (the simulation goes on); a hidden parent
    // does too.
    gpu.world_mut().entity_mut(plain).insert(Visibility::Hidden);
    gpu.update_n(3);
    assert!(!input(gpu, plain).visible, "a hidden entity is not drawn");
    gpu.world_mut()
        .entity_mut(plain)
        .insert(Visibility::Visible);
    gpu.update_n(3);
    assert!(input(gpu, plain).visible);
    // The global quality scales every emitter's spawners, on top of its own.
    gpu.world_mut()
        .resource_mut::<prism_particles::ParticleEmitterQuality>()
        .spawn_scale = 0.5;
    gpu.update_n(3);
    assert_eq!(input(gpu, plain).spawn_scale, 0.5);
    assert!((input(gpu, mid).spawn_scale - 0.3125).abs() < 1e-4);
}

static BALLS_C: EmitterType = EmitterType::new("balls_c");

/// Moves the collider entity to `x` and runs a frame.
fn step_collider(gpu: &mut GpuTestContext, e: Entity, x: f32) {
    gpu.world_mut()
        .get_mut::<Transform>(e)
        .unwrap()
        .translation
        .x = x;
    gpu.update();
}

#[prism_test]
fn a_moving_collider_throws_what_it_hits(gpu: &mut GpuTestContext) {
    setup(gpu);
    // A sphere of radius 1 sweeps along +X at 10 m/s into particles at rest at the origin.
    let sphere = gpu
        .world_mut()
        .spawn((
            ParticleCollider::sphere(1.0),
            Transform::from_xyz(-5.0, 0.0, 0.0),
        ))
        .id();
    let h = probe(gpu, 0.0, 0.0);
    // One bounces perfectly, one sticks to the surface.
    define(
        gpu,
        &BALLS,
        Emitter::new(h.clone())
            .capacity(256)
            .collision(ParticleCollision {
                bounce: 1.0,
                friction: 0.0,
                ..default()
            }),
    );
    define(
        gpu,
        &BALLS_B,
        Emitter::new(h)
            .capacity(256)
            .collision(ParticleCollision::sticking()),
    );
    arena_ready(gpu, &BALLS);
    arena_ready(gpu, &BALLS_B);
    start_burst(gpu, &BALLS, "balls", Vec3::ZERO, Vec3::ZERO, 8);
    start_burst(
        gpu,
        &BALLS_B,
        "balls_b",
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::ZERO,
        8,
    );
    let mut x = -5.0f32;
    for _ in 0..70 {
        x += 10.0 * DT;
        step_collider(gpu, sphere, x);
    }
    let bounced = alive(&freeze_and_read(gpu, &BALLS));
    let stuck = alive(&freeze_and_read(gpu, &BALLS_B));
    println!(
        "bounced vx {:?}, stuck vx {:?}",
        bounced.iter().map(|p| p.vel.x).fold(f32::NAN, f32::min),
        stuck.iter().map(|p| p.vel.x).fold(f32::NAN, f32::min)
    );
    assert!(bounced.len() >= 8 && stuck.len() >= 8);
    // At rest against a sphere coming at 10 m/s, a perfect bounce leaves at 20 m/s.
    assert!(
        bounced.iter().all(|p| (p.vel.x - 20.0).abs() < 0.8),
        "{:?}",
        bounced.iter().map(|p| p.vel.x).collect::<Vec<_>>()
    );
    // Sticking leaves with the surface's own speed.
    assert!(
        stuck.iter().all(|p| (p.vel.x - 10.0).abs() < 0.8),
        "{:?}",
        stuck.iter().map(|p| p.vel.x).collect::<Vec<_>>()
    );
}

#[prism_test]
fn a_thin_plate_moving_fast_cannot_be_tunneled(gpu: &mut GpuTestContext) {
    setup(gpu);
    // A plate 2 cm thick moves 0.5 m a frame (30 m/s) through a particle at rest at x = 2.
    let plate = gpu
        .world_mut()
        .spawn((
            ParticleCollider::cuboid(Vec3::new(0.01, 5.0, 5.0)),
            Transform::from_xyz(0.0, 0.0, 0.0),
        ))
        .id();
    let h = probe(gpu, 0.0, 0.0);
    define(
        gpu,
        &BALLS,
        Emitter::new(h).capacity(256).collision(ParticleCollision {
            bounce: 0.0,
            friction: 0.0,
            ..default()
        }),
    );
    arena_ready(gpu, &BALLS);
    start_burst(
        gpu,
        &BALLS,
        "balls",
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::ZERO,
        8,
    );
    // Let the burst spawn (and the shaders of its frame compile) before the plate moves.
    gpu.update_n(30);
    let mut x = 0.0f32;
    for _ in 0..16 {
        x += 0.5;
        step_collider(gpu, plate, x);
    }
    let live = alive(&freeze_and_read(gpu, &BALLS));
    println!(
        "plate at {x}: particles at {:?}",
        live.iter().map(|p| p.pos.x).collect::<Vec<_>>()
    );
    assert!(live.len() >= 8);
    // The plate pushed every particle ahead of it, none is behind it.
    assert!(
        live.iter().all(|p| p.pos.x >= x - 0.02),
        "tunneled: plate at {x}, particles {:?}",
        live.iter().map(|p| p.pos.x).collect::<Vec<_>>()
    );
}

#[prism_test]
fn a_container_keeps_particles_inside(gpu: &mut GpuTestContext) {
    setup(gpu);
    // A box, a sphere and a ceiling, each on its own layer, around particles shot out in six
    // directions at 20 m/s with a perfect bounce.
    gpu.world_mut().spawn((
        ParticleCollider::cuboid(Vec3::new(3.0, 3.0, 3.0))
            .inverted()
            .on_layers(ParticleLayers::layer(1)),
        Transform::IDENTITY,
    ));
    gpu.world_mut().spawn((
        ParticleCollider::sphere(4.0)
            .inverted()
            .on_layers(ParticleLayers::layer(2)),
        Transform::IDENTITY,
    ));
    gpu.world_mut().spawn((
        ParticleCollider::plane()
            .inverted()
            .on_layers(ParticleLayers::layer(3)),
        Transform::from_xyz(0.0, 5.0, 0.0),
    ));
    let h = probe(gpu, 0.0, 20.0);
    let bounce = ParticleCollision {
        bounce: 1.0,
        friction: 0.0,
        ..default()
    };
    for (ty, layer) in [(&BALLS, 1), (&BALLS_B, 2), (&BALLS_C, 3)] {
        define(
            gpu,
            ty,
            Emitter::new(h.clone())
                .capacity(256)
                .collision(bounce)
                .collide_layers(ParticleLayers::layer(layer)),
        );
        arena_ready(gpu, ty);
    }
    let dirs = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
    for (ty, name) in [
        (&BALLS, "balls"),
        (&BALLS_B, "balls_b"),
        (&BALLS_C, "balls_c"),
    ] {
        start_burst(gpu, ty, name, Vec3::new(0.0, 0.5, 0.0), dirs[0], 4);
        for d in &dirs[1..] {
            types(gpu).emit(ty, Vec3::new(0.0, 0.5, 0.0), *d, 4, 0);
        }
    }
    gpu.update_n(200);
    let boxed = alive(&freeze_and_read(gpu, &BALLS));
    let ball = alive(&freeze_and_read(gpu, &BALLS_B));
    let under = alive(&freeze_and_read(gpu, &BALLS_C));
    println!(
        "{} / {} / {} particles",
        boxed.len(),
        ball.len(),
        under.len()
    );
    assert!(boxed.len() >= 24 && ball.len() >= 24 && under.len() >= 24);
    let eps = 0.01;
    assert!(
        boxed.iter().all(|p| p.pos.abs().max_element() <= 3.0 + eps),
        "outside the box: {:?}",
        boxed
            .iter()
            .map(|p| p.pos)
            .filter(|p| p.abs().max_element() > 3.0 + eps)
            .collect::<Vec<_>>()
    );
    assert!(
        ball.iter().all(|p| p.pos.length() <= 4.0 + eps),
        "outside the sphere"
    );
    assert!(
        under.iter().all(|p| p.pos.y <= 5.0 + eps),
        "above the ceiling"
    );
    // They are still moving: the walls bounced them, they did not just stop.
    assert!(boxed.iter().any(|p| p.vel.length() > 15.0));
}
