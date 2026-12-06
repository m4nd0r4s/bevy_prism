// Exported from materials/material_zoo/glass.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/material_zoo/zoo_glass.wesl",
    model = Unlit,
    prepass = false,
    shadows = false,
    reads_scene_color = true,
)]
struct ZooGlass {
    #[param]
    tint: LinearRgba,
    #[param]
    sky: LinearRgba,
    #[param(range = 0.0..=0.3)]
    strength: f32,
    #[param(range = 0.0..=0.6)]
    dispersion: f32,
    #[param(range = 10.0..=600.0)]
    gloss: f32,
}

impl ZooGlass {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            tint: LinearRgba::new(0.86, 0.96, 1.0, 1.0),
            sky: LinearRgba::new(0.55, 0.7, 0.95, 1.0),
            strength: 0.09,
            dispersion: 0.22,
            gloss: 220.0,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<ZooGlass>();
