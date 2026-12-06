// Exported from materials/dissolve/dissolve.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/dissolve/dissolve.wesl",
    blend = Masked(0.5),
    cull = None,
    double_sided = true,
)]
struct Dissolve {
    #[param]
    tint: LinearRgba,
    #[param(range = 0.0..=1.0)]
    threshold: f32,
    #[param(range = 0.0..=10.0)]
    seed: f32,
    #[param(range = 0.2..=6.0)]
    scale: f32,
    #[param(range = 0.2..=4.0)]
    extent: f32,
    #[param(range = 0.01..=0.3)]
    edge_width: f32,
    #[param(range = 0.0..=20.0)]
    glow: f32,
    #[param]
    edge_a: LinearRgba,
    #[param]
    edge_b: LinearRgba,
}

impl Dissolve {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            tint: LinearRgba::new(0.8, 0.55, 0.35, 1.0),
            threshold: 0.0,
            seed: 1.0,
            scale: 1.6,
            extent: 1.2,
            edge_width: 0.12,
            glow: 9.0,
            edge_a: LinearRgba::new(1.0, 0.3, 0.04, 1.0),
            edge_b: LinearRgba::new(1.0, 0.85, 0.45, 1.0),
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<Dissolve>();
