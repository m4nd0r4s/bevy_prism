// Exported from post/vignette_graph.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;
//
// `stage` is the host's choice (`AfterTonemap` is the usual one): the graph only writes `post()`.

#[derive(PostProcessMaterial, Component, Clone, Debug)]
#[post(shader = "post/vignette_graph.wesl", stage = AfterTonemap)]
struct VignetteGraph {
    #[param]
    color: LinearRgba,
    #[param(range = 0.0..=1.0)]
    intensity: f32,
    #[param]
    radius: f32,
    #[param]
    smoothness: f32,
}

impl VignetteGraph {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            color: LinearRgba::new(0.05, 0.02, 0.08, 1.0),
            intensity: 0.85,
            radius: 0.9,
            smoothness: 1.5,
        }
    }
}

// In your app:
app.add_post_process_material::<VignetteGraph>();
