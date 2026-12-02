//! `Bounds::Gpu`: the GPU's reduction gives each instance's world box and top speed, exactly, with
//! several instances sharing one slice table and slices smaller and larger than a workgroup
//! (prism-9g0.28).

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::arena::decode_bounds;
use prism_particles::prelude::*;
use prism_particles::{Bounds, InstanceInput, Spawn};
use prism_test::{GpuTestContext, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/probe.wesl", capacity = 64)]
struct Probe {
    #[param]
    life: f32,
}

static SMALL: EmitterType = EmitterType::new("bounds_small");
static LARGE: EmitterType = EmitterType::new("bounds_large");

const DT: f32 = 1.0 / 60.0;

fn input(pos: Vec3, time: f32, spawns: u32) -> InstanceInput {
    InstanceInput {
        world_from_local: Mat4::from_translation(pos),
        time,
        dt: DT,
        extra_spawns: spawns,
        ..default()
    }
}

fn check(gpu: &mut GpuTestContext, ty: &EmitterType, rows: &[(Vec3, Vec3, u32)]) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let b = gpu
        .world()
        .resource::<ParticleTypes>()
        .buffers(ty)
        .unwrap()
        .clone();
    let words: Vec<u32> = gpu.read(b.bounds().expect("Bounds::Gpu has the buffer"));
    for (row, (from, to, n)) in rows.iter().enumerate() {
        let (lo, hi, speed) = decode_bounds(&words[row * 8..row * 8 + 8])
            .unwrap_or_else(|| panic!("row {row} has particles"));
        // Particles lie on the segment from -> to; the box is within it and close to its ends.
        let (want_lo, want_hi) = (from.min(*to), from.max(*to));
        assert!(
            lo.cmpge(want_lo - Vec3::splat(1e-4)).all()
                && hi.cmple(want_hi + Vec3::splat(1e-4)).all(),
            "row {row}: box {lo:?}..{hi:?} outside {want_lo:?}..{want_hi:?}"
        );
        let span = want_hi - want_lo;
        assert!(
            (hi - lo).cmpge(span * 0.7).all(),
            "row {row}: box {lo:?}..{hi:?} much smaller than {span:?}"
        );
        assert_eq!(speed, 0.0);
        assert_eq!(words[row * 8 + 7], *n, "row {row}: live count");
    }
}

#[prism_test]
fn the_gpu_measures_each_instances_box(gpu: &mut GpuTestContext) {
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
        .add_particle_module::<Probe>();
    gpu.set_frame_budget(3000);
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<Probe>>()
        .add(Probe { life: 1000.0 });
    let (small, large) = (module.clone(), module);
    for (ty, emitter) in [
        (
            &SMALL,
            Emitter::new(small)
                .capacity(64)
                .budget(64 * 4)
                .spawn(Spawn::rate(0.0))
                .bounds(Bounds::gpu(0.5)),
        ),
        (
            &LARGE,
            Emitter::new(large)
                .capacity(600)
                .budget(768 * 4)
                .spawn(Spawn::rate(0.0))
                .bounds(Bounds::gpu(0.5)),
        ),
    ] {
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .define(ty, emitter)
            .unwrap();
    }
    gpu.update_until("the arenas", 1200, |w: &mut World| {
        let t = w.resource::<ParticleTypes>();
        t.buffers(&SMALL).is_some() && t.buffers(&LARGE).is_some()
    });
    let small_tracks = [
        (Vec3::new(5.0, 2.0, 1.0), Vec3::new(5.0, 2.0, 1.0), 4),
        (Vec3::new(-3.0, 0.0, 0.0), Vec3::new(4.0, 1.0, -2.0), 40),
        (Vec3::new(10.0, -8.0, 3.0), Vec3::new(10.0, -2.0, 3.0), 50),
    ];
    let large_tracks = [
        (Vec3::new(0.0, 0.0, 0.0), Vec3::new(20.0, 0.0, -6.0), 500),
        (Vec3::new(-7.0, 3.0, 2.0), Vec3::new(-7.0, 3.0, 2.0), 3),
    ];
    let ids_small: Vec<_> = small_tracks
        .iter()
        .map(|(from, _, _)| {
            gpu.world_mut()
                .resource_mut::<ParticleTypes>()
                .start(&SMALL, input(*from, 0.0, 0))
                .unwrap()
        })
        .collect();
    let ids_large: Vec<_> = large_tracks
        .iter()
        .map(|(from, _, _)| {
            gpu.world_mut()
                .resource_mut::<ParticleTypes>()
                .start(&LARGE, input(*from, 0.0, 0))
                .unwrap()
        })
        .collect();
    gpu.update_until("the types to run", 1800, |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        ["bounds_small", "bounds_large"]
            .iter()
            .all(|n| d.get(n).is_some_and(|t| t.dispatches > 0))
    });
    // Both moves in the same frames: the spawns of a frame lie between the previous and current
    // position of each instance.
    let mut t = DT;
    for step in 0..2 {
        t += DT;
        for (id, (from, to, n)) in ids_small.iter().zip(&small_tracks) {
            let pos = if step == 0 { *from } else { *to };
            gpu.world_mut()
                .resource_mut::<ParticleTypes>()
                .set_input(*id, input(pos, t, if step == 1 { *n } else { 0 }));
        }
        for (id, (from, to, n)) in ids_large.iter().zip(&large_tracks) {
            let pos = if step == 0 { *from } else { *to };
            gpu.world_mut()
                .resource_mut::<ParticleTypes>()
                .set_input(*id, input(pos, t, if step == 1 { *n } else { 0 }));
        }
        gpu.update();
    }
    check(gpu, &SMALL, &small_tracks);
    check(gpu, &LARGE, &large_tracks);
}
