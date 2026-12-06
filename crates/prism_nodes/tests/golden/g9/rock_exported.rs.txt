// Exported from materials/rock_graph.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.

use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock_exported.wesl")]
struct RockExported {
    #[param]
    tint: LinearRgba,
    #[param]
    moss_tint: LinearRgba,
    #[param]
    scale: f32,
    #[param(range = 0.0..=1.0)]
    moss_amount: f32,
    #[texture]
    albedo: Handle<Image>,
    #[texture]
    normal: Option<Handle<Image>>,
    #[texture]
    moss_tex: Handle<Image>,
    #[variant]
    triplanar: bool,
    #[variant]
    mossy: bool,
    /// Per entity (the generated `<Type>Instance` component).
    #[instance]
    wetness: f32,
}

impl RockExported {
    /// The defaults of the graph.
    fn new() -> Self {
        Self {
            tint: LinearRgba::new(1.0, 0.97, 0.92, 1.0),
            moss_tint: LinearRgba::new(0.9, 1.0, 0.55, 1.0),
            scale: 0.55,
            moss_amount: 0.85,
            albedo: Handle::default(),
            normal: None,
            moss_tex: Handle::default(),
            triplanar: true,
            mossy: true,
            wetness: 0.0,
        }
    }
}

// In your app (`add_surface_material_asset` also loads the type's `.mat.ron` files):
app.add_surface_material::<RockExported>();

// A texture's loading settings (`normal_map`, `srgb`) are not part of the graph: add them to its
// `#[texture(..)]` attribute where the image needs them.
