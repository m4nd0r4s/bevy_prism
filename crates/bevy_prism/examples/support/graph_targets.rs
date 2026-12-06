//! What `graph_post`, `graph_particles` and `tests/graph_targets.rs` share: the typed hosts of the
//! post and particle graphs of session G8 and their hand-written twins. Each pair has the same
//! fields and the same defaults, so the graph and the WESL it mirrors are compared on the same
//! values.
#![allow(dead_code)]

use bevy::prelude::*;
use bevy_prism::particles::{ParticleCurve, ParticleGradient};
use bevy_prism::prelude::*;

/// The vignette of `assets/post/vignette.wesl`, written by hand (`post_effects` uses it).
#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/vignette.wesl", stage = AfterTonemap)]
pub struct Vignette {
    #[param]
    pub color: LinearRgba,
    #[param(range = 0.0..=1.0)]
    pub intensity: f32,
    #[param]
    pub radius: f32,
    #[param]
    pub smoothness: f32,
}

/// The same vignette as a graph (`assets/post/vignette_graph.pgraph`): the fields are the twin's.
#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/vignette_graph.pgraph", stage = AfterTonemap)]
pub struct VignetteGraph {
    #[param]
    pub color: LinearRgba,
    #[param(range = 0.0..=1.0)]
    pub intensity: f32,
    #[param]
    pub radius: f32,
    #[param]
    pub smoothness: f32,
}

/// The values both vignettes start with (the defaults of `post_effects`).
pub const VIGNETTE: (LinearRgba, f32, f32, f32) =
    (LinearRgba::new(0.05, 0.02, 0.08, 1.0), 0.85, 0.9, 1.5);

impl Vignette {
    pub fn new() -> Self {
        let (color, intensity, radius, smoothness) = VIGNETTE;
        Self { color, intensity, radius, smoothness }
    }
}

impl VignetteGraph {
    pub fn new() -> Self {
        let (color, intensity, radius, smoothness) = VIGNETTE;
        Self { color, intensity, radius, smoothness }
    }
}

/// Fields of an embers module (the twin pair below has exactly these).
macro_rules! embers {
    ($(#[$meta:meta])* $name:ident) => {
        #[derive(ParticleModule, Asset, TypePath, Clone)]
        $(#[$meta])*
        pub struct $name {
            /// Radius of the disc the embers rise from, m.
            #[param(range = 0.0..=1.5)]
            pub radius: f32,
            /// Rise speed, m/s (bindable per player).
            #[param(range = 0.2..=4.0)]
            pub rise: f32,
            /// Mean life, s.
            #[param(range = 0.5..=4.0)]
            pub life: f32,
            /// Strength of the gust.
            #[param(range = 0.0..=3.0)]
            pub sway: f32,
            /// Size at a size curve of 1, m.
            #[param(range = 0.02..=0.4)]
            pub base_size: f32,
            /// Multiplies the gradient.
            #[param]
            pub tint: LinearRgba,
            /// Size multiplier over the life.
            #[curve]
            pub size_over_life: ParticleCurve<f32>,
            /// Color over the life (linear; alpha is the opacity).
            #[gradient]
            pub color_over_life: ParticleGradient,
        }

        impl $name {
            pub fn new() -> Self {
                Self {
                    radius: 0.45,
                    rise: 1.6,
                    life: 2.4,
                    sway: 0.9,
                    base_size: 0.12,
                    tint: LinearRgba::WHITE,
                    size_over_life: ParticleCurve::keys([(0.0, 0.1), (0.2, 1.0), (1.0, 0.0)]).smooth(),
                    color_over_life: ParticleGradient::keys([
                        (0.0, LinearRgba::new(1.0, 0.85, 0.45, 1.0)),
                        (0.45, LinearRgba::new(1.0, 0.3, 0.06, 0.9)),
                        (1.0, LinearRgba::new(0.2, 0.03, 0.02, 0.0)),
                    ]),
                }
            }
        }
    };
}

embers! {
    /// The embers written by hand (`assets/vfx/graph_embers_ref.wesl`).
    #[particles(shader = "vfx/graph_embers_ref.wesl", capacity = 8192)]
    EmbersRef
}

embers! {
    /// The same embers as a graph (`assets/vfx/graph_embers.pgraph`).
    #[particles(shader = "vfx/graph_embers.pgraph", capacity = 8192)]
    GraphEmbers
}

/// Pixels (RGBA) that differ between two captures of the same size, and how many there are.
pub fn differing(a: &Image, b: &Image) -> (usize, usize) {
    let (Some(da), Some(db)) = (a.data.as_deref(), b.data.as_deref()) else {
        return (usize::MAX, 0);
    };
    let n = da.len() / 4;
    if da.len() != db.len() {
        return (usize::MAX, n);
    }
    let bad = da
        .as_chunks::<4>()
        .0
        .iter()
        .zip(db.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count();
    (bad, n)
}
