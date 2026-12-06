// Exported from materials/material_zoo/hologram.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/material_zoo/zoo_hologram.wesl",
    model = Unlit,
    blend = Additive,
    cull = None,
    double_sided = true,
    fog = false,
    depth_write = false,
    prepass = false,
    shadows = false,
)]
struct ZooHologram {
    #[param]
    tint: LinearRgba,
    #[param(range = 4.0..=120.0)]
    scan_density: f32,
    #[param(range = 0.0..=8.0)]
    scroll: f32,
    #[param(range = 0.0..=0.3)]
    glitch: f32,
    #[param(range = 0.5..=6.0)]
    rim_power: f32,
    #[param(range = 0.0..=8.0)]
    intensity: f32,
}

impl ZooHologram {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            tint: LinearRgba::new(0.1, 0.75, 1.0, 1.0),
            scan_density: 46.0,
            scroll: 2.2,
            glitch: 0.07,
            rim_power: 2.2,
            intensity: 2.4,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<ZooHologram>();
