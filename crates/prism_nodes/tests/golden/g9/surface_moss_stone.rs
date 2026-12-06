// Exported from materials/moss_stone.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/moss_stone.wesl")]
struct MossStone {
    #[param]
    tint: LinearRgba,
    #[param]
    moss_tint: LinearRgba,
    #[param(range = 0.05..=4.0)]
    scale: f32,
    #[param(range = 0.0..=1.0)]
    moss_amount: f32,
    #[texture]
    albedo: Handle<Image>,
    #[variant]
    triplanar: bool,
}

impl MossStone {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            tint: LinearRgba::new(0.62, 0.58, 0.52, 1.0),
            moss_tint: LinearRgba::new(0.18, 0.32, 0.08, 1.0),
            scale: 0.5,
            moss_amount: 0.6,
            albedo: Handle::default(),
            triplanar: true,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<MossStone>();

// A texture's loading settings (`normal_map`, `srgb`) are not part of the graph: add them to its
// `#[texture(..)]` attribute where the image needs them.
