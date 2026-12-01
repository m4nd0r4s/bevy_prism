//! Layouts, modules, curves and gradients end to end (VFX session V1): a custom
//! `#[derive(ParticleLayout)]` with every role and custom attributes of several types, a module
//! with `#[curve]` and `#[gradient]` fields, a layout with no velocity, and the deprecated v1
//! names. The particles are simulated on the GPU and read back as the layout's own Rust struct.
#![allow(deprecated)] // these tests drive the `ParticleEffect` wrapper

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::types::ParticleCore;
use prism_vfx::{ParticleCurve, ParticleGradient};

/// Every role, plus three custom attributes (an `f32`, a cold `u32` and a `Vec2`).
#[derive(ParticleLayout, Clone, Copy, Debug, PartialEq)]
struct Ember {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(rotation)]
    spin: f32,
    heat: f32,
    #[particle(cold)]
    tag: u32,
    jitter: Vec2,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = Ember, shader = "vfx/embers.wesl", capacity = 4096, name = "embers")]
struct Embers {
    #[param]
    lift: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    color_over_life: ParticleGradient,
}

/// Position, age, lifetime and size: no velocity, no color, no rotation.
#[derive(ParticleLayout, Clone, Copy, Debug, PartialEq)]
struct Pin {
    #[particle(position)]
    pos: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = Pin, shader = "vfx/pins.wesl", capacity = 1024)]
struct Pins {
    #[param]
    unused: f32,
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
        .add_vfx_module::<Embers>()
        .add_vfx_module::<Pins>();
    gpu.set_frame_budget(2000);
}

fn stats(gpu: &GpuTestContext, e: Entity) -> ParticleEffectStats {
    *gpu.world().get::<ParticleEffectStats>(e).expect("stats")
}

fn warm(gpu: &mut GpuTestContext, e: Entity) {
    gpu.update_until("first readback of the effect", 1200, |w: &mut World| {
        w.get::<ParticleEffectStats>(e)
            .is_some_and(|s| s.updates > 0 && s.alive > 0)
    });
}

/// Stops simulated time (dt = 0) and lets the pipeline drain, so that separate reads of the two
/// buffers of a particle see the same state (a read can take a few frames).
fn freeze(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
}

/// The live particles as the layout's own struct.
fn read<L: ParticleLayout>(gpu: &mut GpuTestContext, e: Entity) -> Vec<L> {
    let b = gpu.world().get::<ParticleBuffers>(e).unwrap().clone();
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let cold: Vec<<L as ParticleLayout>::Cold> = gpu.read(&b.looks_as::<L>());
    core.iter()
        .zip(&cold)
        .filter(|(c, _)| c.life > 0.0)
        .map(|(c, l)| L::from_gpu(c, l))
        .collect()
}

#[prism_test]
fn custom_layout_curves_and_gradients(gpu: &mut GpuTestContext) {
    setup(gpu);
    let size = ParticleCurve::keys([(0.0, 0.1), (0.3, 0.5), (1.0, 0.0)]);
    let color = ParticleGradient::keys([
        (0.0, LinearRgba::new(1.0, 0.9, 0.5, 1.0)),
        (0.5, LinearRgba::new(1.0, 0.3, 0.05, 0.8)),
        (1.0, LinearRgba::new(0.1, 0.1, 0.1, 0.0)),
    ]);
    let (size_lut, color_lut) = (size.bake(), color.bake());
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Embers>>()
        .add(Embers {
            lift: 1.5,
            size_over_life: size,
            color_over_life: color,
        });
    let e = gpu.spawn((
        ParticleEffect::new(h).burst(1000).with_stats(),
        Transform::from_xyz(0.0, 1.0, 0.0),
    ));
    warm(gpu, e);
    gpu.update_n(30);
    freeze(gpu);
    let ps = read::<Ember>(gpu, e);
    assert_eq!(ps.len(), 1000, "a burst of 1000 is alive after 0.5 s");
    let (mut worst_size, mut worst_color, mut worst_heat, mut worst_spin) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in &ps {
        // The hooks ran on the layout's struct and the split is invisible to them.
        let t = (p.age / p.life).clamp(0.0, 1.0);
        worst_heat = worst_heat.max((p.heat - (1.0 - t)).abs());
        worst_spin = worst_spin.max((p.spin - (0.5 + 2.0 * p.age)).abs());
        // The curve and the gradient, sampled on the GPU from the baked tables.
        worst_size = worst_size.max((p.size - ParticleCurve::sample_baked(&size_lut, t)).abs());
        let want = ParticleGradient::sample_baked(&color_lut, t);
        worst_color = worst_color.max((p.color - want).abs().max_element());
        // Cold attributes that `update` never writes survive the cold writes of the others.
        assert!((1..=1000).contains(&p.tag), "tag {}", p.tag);
        assert_eq!(p.jitter, Vec2::new(0.25, -0.5));
        // Hot attributes: it moves (velocity) and rises (lift).
        assert!(p.pos.y > 1.0 && p.vel.length() > 0.5);
    }
    println!(
        "custom_layout: 1000 particles; heat {worst_heat:e}, spin {worst_spin:e}, size {worst_size:e}, color {worst_color:e}"
    );
    assert!(
        worst_heat < 1e-4 && worst_spin < 1e-4,
        "heat {worst_heat}, spin {worst_spin}"
    );
    assert!(worst_size < 1e-5, "curve: {worst_size}");
    assert!(worst_color < 1e-5, "gradient: {worst_color}");
    // The tags are the spawn indices: a permutation of 1..=1000.
    let mut tags: Vec<u32> = ps.iter().map(|p| p.tag).collect();
    tags.sort_unstable();
    assert!(tags.windows(2).all(|w| w[0] < w[1]), "tags are unique");
    // Changing a curve is an asset write, not a pipeline rebuild: the next frames follow the new
    // table.
    let flat = ParticleCurve::constant(0.25);
    let id = gpu
        .world()
        .get::<ParticleEffect>(e)
        .unwrap()
        .module()
        .id()
        .typed::<Embers>();
    gpu.world_mut()
        .resource_mut::<Assets<Embers>>()
        .get_mut(id)
        .unwrap()
        .size_over_life = flat;
    gpu.update_n(8);
    let ps = read::<Ember>(gpu, e);
    assert!(
        ps.iter().all(|p| (p.size - 0.25).abs() < 1e-5),
        "the new curve is sampled"
    );
}

#[prism_test]
fn a_layout_without_velocity_stays_put(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Pins>>()
        .add(Pins { unused: 0.0 });
    let e = gpu.spawn((
        ParticleEffect::new(h).burst(200).with_stats(),
        Transform::from_xyz(5.0, 0.0, 0.0),
    ));
    warm(gpu, e);
    freeze(gpu);
    let first = read::<Pin>(gpu, e);
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )));
    gpu.update_n(30);
    freeze(gpu);
    let later = read::<Pin>(gpu, e);
    assert_eq!((first.len(), later.len()), (200, 200));
    for p in &later {
        assert!((p.pos - Vec3::new(5.0, 0.0, 0.0)).abs().max_element() <= 1.0 + 1e-5);
        assert_eq!(p.size, 0.2);
    }
    // No integration: every particle is where `spawn` put it (sorted comparison of the bags).
    let key = |p: &Pin| (p.pos.x.to_bits(), p.pos.y.to_bits(), p.pos.z.to_bits());
    let (mut a, mut b) = (first, later);
    a.sort_by_key(key);
    b.sort_by_key(key);
    assert!(
        a.iter().zip(&b).all(|(x, y)| x.pos == y.pos),
        "no velocity: nothing moves"
    );
    assert!(b.iter().all(|p| p.age > 0.4), "but they age");
    assert_eq!(stats(gpu, e).alive, 200);
}

#[test]
fn layout_wesl_is_published_per_layout() {
    // The layout's module and its cold struct are generated from the Rust struct.
    assert_eq!(<Ember as ParticleLayout>::MODULE, "prism_generated::ember");
    const { assert!(<Ember as ParticleLayout>::HAS_VELOCITY) };
    const { assert!(!<Pin as ParticleLayout>::HAS_VELOCITY) };
    let w = <Ember as ParticleLayout>::wesl();
    assert!(
        w.contains("import prism_generated::ember_cold::EmberCold;"),
        "{w}"
    );
    assert!(w.contains("    jitter: vec2<f32>,"), "{w}");
    // Cold header first, then the custom fields in declaration order.
    let cold = <<Ember as ParticleLayout>::Cold as prism_gpu::GpuType>::wgsl_definitions();
    let at = |n: &str| cold.find(n).unwrap_or_else(|| panic!("{n} in {cold}"));
    assert!(at("color") < at("size") && at("size") < at("rotation") && at("rotation") < at("heat"));
    assert!(at("heat") < at("tag") && at("tag") < at("jitter"), "{cold}");
    assert_eq!(
        <<Ember as ParticleLayout>::Cold as prism_gpu::GpuLayout>::SIZE % 16,
        0
    );
}

#[test]
#[should_panic(expected = "are both")]
fn a_module_and_its_layout_cannot_share_a_name() {
    #[derive(ParticleLayout, Clone, Copy)]
    struct Clash {
        #[particle(position)]
        pos: Vec3,
        #[particle(age)]
        age: f32,
        #[particle(lifetime)]
        life: f32,
    }
    #[derive(ParticleModule, Asset, TypePath, Clone)]
    #[particles(layout = Clash, shader = "vfx/x.wesl", capacity = 8, name = "clash")]
    struct ClashModule {
        #[param]
        x: f32,
    }
    App::new().add_particle_module::<ClashModule>();
}

/// The v1 names: `VfxModule`, `#[vfx(..)]` and `VfxMaterial` still compile (with deprecation
/// warnings) and mean the same thing.
#[allow(deprecated)]
mod v1_names {
    use super::*;

    #[derive(VfxModule, Asset, TypePath, Clone)]
    #[vfx(shader = "vfx/steady.wesl", capacity = 64)]
    pub struct Old {
        #[param]
        pub life: f32,
    }

    #[test]
    fn a_v1_module_is_a_particle_module_with_the_standard_layout() {
        fn is_particle_module<M: ParticleModule<Layout = StdParticle>>() {}
        is_particle_module::<Old>();
        fn is_vfx_module<M: VfxModule>() {}
        is_vfx_module::<Old>();
        assert_eq!(Old::info().capacity, 64);
        assert_eq!(Old::NAME, "old");
        assert_eq!(Old::MODULE, "prism_generated::old");
        assert!(Old::info().integrate);
    }
}
