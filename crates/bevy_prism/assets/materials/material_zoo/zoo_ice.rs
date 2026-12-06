// Exported from materials/material_zoo/ice.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/material_zoo/zoo_ice.wesl", features(subsurface))]
struct ZooIce {
    #[param]
    ice: LinearRgba,
    #[param]
    deep: LinearRgba,
    #[param(range = 0.4..=6.0)]
    crack_scale: f32,
    #[param(range = 0.01..=0.3)]
    crack_width: f32,
    #[param(range = 0.0..=4.0)]
    inner_glow: f32,
}

impl ZooIce {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            ice: LinearRgba::new(0.55, 0.8, 0.95, 1.0),
            deep: LinearRgba::new(0.02, 0.28, 0.6, 1.0),
            crack_scale: 1.6,
            crack_width: 0.07,
            inner_glow: 1.4,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<ZooIce>();
