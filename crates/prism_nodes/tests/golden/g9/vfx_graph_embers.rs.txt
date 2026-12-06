// Exported from vfx/graph_embers.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::particles::{ParticleCurve, ParticleGradient};
use bevy_prism::prelude::*;
//
// `capacity` is the host's choice: the graph only writes `spawn()` and `update()`.

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/graph_embers.wesl", capacity = 8192)]
struct GraphEmbers {
    #[param(range = 0.0..=1.5)]
    radius: f32,
    #[param(range = 0.2..=4.0)]
    rise: f32,
    #[param(range = 0.5..=4.0)]
    life: f32,
    #[param(range = 0.0..=3.0)]
    sway: f32,
    #[param(range = 0.02..=0.4)]
    base_size: f32,
    #[param]
    tint: LinearRgba,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    color_over_life: ParticleGradient,
}

impl GraphEmbers {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            radius: 0.45,
            rise: 1.6,
            life: 2.4,
            sway: 0.9,
            base_size: 0.12,
            tint: LinearRgba::new(1.0, 1.0, 1.0, 1.0),
            size_over_life: ParticleCurve::keys([(0.0, 1.0), (1.0, 1.0)]),
            color_over_life: ParticleGradient::keys([(0.0, LinearRgba::WHITE), (1.0, LinearRgba::WHITE)]),
        }
    }
}

// In your app:
app.add_particle_module::<GraphEmbers>();
