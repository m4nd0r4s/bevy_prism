//! The particle debug tools on the GPU (V6, `debug` feature):
//!
//! - **NaN/Inf check**: a module that injects a NaN position, a NaN in a custom attribute and an
//!   infinite size into known particles; the report names the emitter type and each attribute with
//!   the exact count, and the highlight repairs and paints them;
//! - **picker**: a click on a particle's pixel finds that particle (and not its neighbours), with
//!   all its attributes by name, and follows it frame by frame; a pixel with nothing under it is a
//!   miss.

use bevy::camera::RenderTarget;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use prism_particles::debug::{ParticleDebug, ParticleNanReport, ParticlePick, PickRequest};
use prism_particles::prelude::*;
use prism_particles::{Spawn, StdParticle};
use prism_test::{GpuTestContext, ParticleSim, prism_test};

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/nan_probe.wesl", capacity = 256)]
struct NanProbe {
    #[param]
    zero: u32,
}

const SIZE: u32 = 256;
/// Pixels per meter at the origin (the camera is 6 m away, 45 degrees vertical FOV).
const PX_PER_M: f32 = SIZE as f32 / (2.0 * 6.0 * 0.414_213_57);

fn sim(gpu: &mut GpuTestContext) -> ParticleSim<'_, NanProbe> {
    ParticleSim::new(gpu, NanProbe { zero: 0 }).spawn(Spawn::burst(100))
}

#[prism_test]
fn the_nan_check_names_the_attribute_and_the_type(gpu: &mut GpuTestContext) {
    let mut sim = sim(gpu);
    sim.gpu().world_mut().resource_mut::<ParticleDebug>().nan = true;
    sim.run_seconds(0.25);
    // The report is a couple of frames behind: let it settle.
    sim.gpu().update_n(6);
    let report = sim.gpu().world().resource::<ParticleNanReport>().clone();
    assert_eq!(report.types.len(), 1, "{report:?}");
    let t = &report.types[0];
    assert_eq!(t.module, "nan_probe");
    assert!(t.type_name.starts_with("particle_sim"), "{}", t.type_name);
    let count = |n: &str| {
        t.attributes
            .iter()
            .find(|a| a.name == n)
            .map(|a| a.count)
            .unwrap_or(0)
    };
    assert_eq!(count("pos"), 25, "{t:?}");
    assert_eq!(count("custom"), 25, "{t:?}");
    assert_eq!(count("size"), 25, "{t:?}");
    assert_eq!(count("vel"), 0);
    assert_eq!(
        t.attributes.len(),
        3,
        "only the three that were injected: {t:?}"
    );
    assert_eq!(
        t.bad_particles, 75,
        "a particle with one bad attribute counts once"
    );
    assert!(t.first_slot.is_some());
    assert!(report.any() && report.total() == 75);
    println!("NaN check: {t:?}");
}

#[prism_test]
fn the_nan_check_is_off_until_asked_and_clean_types_report_nothing(gpu: &mut GpuTestContext) {
    let mut sim = sim(gpu);
    sim.run_seconds(0.1);
    sim.gpu().update_n(4);
    assert!(
        sim.gpu()
            .world()
            .resource::<ParticleNanReport>()
            .types
            .is_empty(),
        "nothing runs while the check is off"
    );
}

#[prism_test]
fn the_highlight_repairs_what_it_finds_and_paints_it_magenta(gpu: &mut GpuTestContext) {
    let mut sim = sim(gpu);
    {
        let mut dbg = sim.gpu().world_mut().resource_mut::<ParticleDebug>();
        dbg.nan = true;
        dbg.highlight_nan = true;
    }
    sim.run_seconds(0.1);
    let ps: Vec<StdParticle> = sim.read();
    assert_eq!(ps.len(), 100);
    let magenta = |p: &StdParticle| p.color == Vec4::new(1.0, 0.0, 1.0, 1.0);
    assert_eq!(
        ps.iter().filter(|p| magenta(p)).count(),
        75,
        "the bad ones are magenta"
    );
    assert!(
        ps.iter().all(|p| p.pos.is_finite() && p.size.is_finite()),
        "and they can be drawn: finite position and size"
    );
    // A clean particle is left alone.
    let clean: Vec<&StdParticle> = ps.iter().filter(|p| !magenta(p)).collect();
    assert_eq!(clean.len(), 25);
    assert!(
        clean
            .iter()
            .all(|p| p.color == Vec4::new(0.2, 0.9, 0.3, 1.0))
    );
}

/// An offscreen camera 6 m from the origin looking at it.
fn camera(gpu: &mut GpuTestContext) -> Entity {
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            SIZE,
            SIZE,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.world_mut()
        .spawn((
            Camera3d::default(),
            Camera {
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            RenderTarget::Image(target.into()),
            Msaa::Off,
            Tonemapping::None,
            DebandDither::Disabled,
            Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        ))
        .id()
}

#[prism_test]
fn a_click_picks_the_particle_under_the_pixel_and_follows_it(gpu: &mut GpuTestContext) {
    let cam = camera(gpu);
    let mut sim = sim(gpu).emitter_with(|e| e.bounds(Bounds::None));
    sim.run_seconds(0.1);
    // Particle k sits at x = (k - 50) * 0.06 m; the clean ones are k % 4 == 3. Take k = 71.
    let k = 71.0f32;
    let x_m = (k - 50.0) * 0.06;
    let pixel = Vec2::new(SIZE as f32 / 2.0 + x_m * PX_PER_M, SIZE as f32 / 2.0);
    sim.gpu().world_mut().resource_mut::<ParticleDebug>().pick = Some(PickRequest {
        camera: cam,
        cursor: pixel,
        radius: 1.0,
    });
    sim.gpu()
        .update_until("the pick to be answered", 60, |w: &mut World| {
            w.resource::<ParticlePick>().answered > 0
        });
    let pick = sim.gpu().world().resource::<ParticlePick>();
    let p = pick.picked.clone().expect("a particle was under the pixel");
    assert_eq!(p.module, "nan_probe");
    let index = p.attribute("custom").unwrap().floats()[3];
    assert_eq!(
        index, k,
        "the particle whose spawn index is {k}, not a neighbour ({p:?})"
    );
    assert!(p.alive && p.candidates >= 1);
    let pos = p.floats("pos").unwrap();
    assert!((pos[0] - x_m).abs() < 1e-4 && pos[1] == 0.0, "{pos:?}");
    assert_eq!(p.floats("size").unwrap(), [0.2]);
    assert_eq!(
        p.attribute("pos").unwrap().text(),
        format!("({x_m:.4}, 0.0000, 0.0000)")
    );
    assert!(
        p.depth > 5.5 && p.depth < 6.5,
        "6 m from the camera: {}",
        p.depth
    );
    assert_eq!(p.instance_row, 0);
    // Followed: a new frame's attributes of the same slot, until cleared.
    let frame = p.frame;
    sim.steps(5);
    sim.gpu().update_n(6);
    let again = sim
        .gpu()
        .world()
        .resource::<ParticlePick>()
        .picked
        .clone()
        .unwrap();
    assert_eq!(again.slot, p.slot);
    assert!(again.frame > frame, "{} > {frame}", again.frame);
    assert!(again.floats("age").unwrap()[0] > p.floats("age").unwrap()[0]);
    sim.gpu().world_mut().resource_mut::<ParticlePick>().clear();

    // A pixel with nothing under it is a miss.
    sim.gpu().world_mut().resource_mut::<ParticleDebug>().pick = Some(PickRequest {
        camera: cam,
        cursor: Vec2::new(10.0, 10.0),
        radius: 4.0,
    });
    sim.gpu().update_until("the miss", 60, |w: &mut World| {
        w.resource::<ParticlePick>().answered > 1
    });
    let pick = sim.gpu().world().resource::<ParticlePick>();
    assert!(pick.picked.is_none() && pick.misses == 1);
}
