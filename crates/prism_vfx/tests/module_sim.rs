//! A user module tested with `prism_test::ParticleSim` instead of a player and a camera: the
//! custom-layout `Embers` of `tests/layout.rs` (curve, gradient, cold attributes), stepped 30 fixed
//! 1/60 s steps and read back as the layout's own struct. The same checks as
//! `custom_layout_curves_and_gradients`, in a third of the setup.

use prism_test::{GpuTestContext, ParticleSim, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::{ParticleCurve, ParticleGradient, Spawn};

use bevy::prelude::*;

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

fn embers() -> Embers {
    Embers {
        lift: 1.5,
        size_over_life: ParticleCurve::keys([(0.0, 0.1), (0.3, 0.5), (1.0, 0.0)]),
        color_over_life: ParticleGradient::keys([
            (0.0, LinearRgba::new(1.0, 0.9, 0.5, 1.0)),
            (0.5, LinearRgba::new(1.0, 0.3, 0.05, 0.8)),
            (1.0, LinearRgba::new(0.1, 0.1, 0.1, 0.0)),
        ]),
    }
}

#[prism_test]
fn embers_follow_their_curve_gradient_and_hooks(gpu: &mut GpuTestContext) {
    let module = embers();
    let (size_lut, color_lut) = (module.size_over_life.bake(), module.color_over_life.bake());
    let mut sim = ParticleSim::new(gpu, module)
        .seed(3)
        .spawn(Spawn::burst(1000))
        .at(Vec3::new(0.0, 1.0, 0.0));
    sim.run_seconds(0.5);
    let ps = sim.read();
    assert_eq!(ps.len(), 1000, "a burst of 1000 is alive after 0.5 s");
    let (mut worst_size, mut worst_color, mut worst_heat) = (0.0f32, 0.0f32, 0.0f32);
    for p in &ps {
        // `update` runs before the age advances: what it computed is one step behind `age`.
        let t = ((p.age - sim.dt()) / p.life).clamp(0.0, 1.0);
        worst_heat = worst_heat.max((p.heat - (1.0 - t)).abs());
        worst_size = worst_size.max((p.size - ParticleCurve::sample_baked(&size_lut, t)).abs());
        let want = ParticleGradient::sample_baked(&color_lut, t);
        worst_color = worst_color.max((p.color - want).abs().max_element());
        assert_eq!(p.jitter, Vec2::new(0.25, -0.5), "a cold attribute survives");
        assert!(p.pos.y > 1.0, "it rises from the instance's origin");
    }
    assert!(worst_heat < 1e-4, "heat {worst_heat}");
    assert!(worst_size < 1e-5, "curve {worst_size}");
    assert!(worst_color < 1e-5, "gradient {worst_color}");
    let mut tags: Vec<u32> = ps.iter().map(|p| p.tag).collect();
    tags.sort_unstable();
    assert_eq!(
        tags,
        (1..=1000).collect::<Vec<u32>>(),
        "the tags are the spawn indices"
    );

    // A live edit of the curve, between two steps: the next step samples the new table.
    sim.edit(|m| m.size_over_life = ParticleCurve::constant(0.25));
    sim.steps(4);
    assert!(
        sim.read().iter().all(|p| (p.size - 0.25).abs() < 1e-5),
        "the edited curve is sampled"
    );
    println!("ParticleSim embers: heat {worst_heat:e}, size {worst_size:e}, color {worst_color:e}");
}
