// Exported from materials/material_zoo/lava.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/material_zoo/zoo_lava.wesl")]
struct ZooLava {
    #[param]
    hot: LinearRgba,
    #[param]
    crust: LinearRgba,
    #[param(range = 0.0..=1.0)]
    speed: f32,
    #[param(range = 0.2..=0.8)]
    crust_amount: f32,
    #[param(range = 0.0..=12.0)]
    glow: f32,
}

impl ZooLava {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            hot: LinearRgba::new(1.0, 0.5, 0.08, 1.0),
            crust: LinearRgba::new(0.035, 0.022, 0.02, 1.0),
            speed: 0.22,
            crust_amount: 0.46,
            glow: 1.35,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<ZooLava>();
