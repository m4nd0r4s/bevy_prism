// Exported from materials/material_zoo/force_field.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/material_zoo/zoo_force_field.wesl",
    model = Unlit,
    blend = Additive,
    cull = None,
    double_sided = true,
    fog = false,
    depth_write = false,
    prepass = false,
    shadows = false,
)]
struct ZooForceField {
    #[param]
    tint: LinearRgba,
    #[param(range = 0.05..=2.0)]
    edge_width: f32,
    #[param(range = 1.0..=12.0)]
    cells: f32,
    #[param(range = 0.0..=3.0)]
    pulse_speed: f32,
    #[param(range = 0.0..=8.0)]
    intensity: f32,
}

impl ZooForceField {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            tint: LinearRgba::new(0.25, 0.65, 1.0, 1.0),
            edge_width: 0.45,
            cells: 4.2,
            pulse_speed: 0.55,
            intensity: 2.2,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<ZooForceField>();
