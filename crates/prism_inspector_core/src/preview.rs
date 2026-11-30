//! Material preview (prism-0cz.22, `docs/phase-4-design.md` §5.2/§5.3): the selected material on a
//! sphere, rendered by its own camera into an image.
//!
//! The scene (one camera, one mesh, one directional light) lives on its own
//! [`RenderLayers`] layer ([`PREVIEW_LAYER`]), so the
//! game's cameras never draw it and the preview never draws the game's entities. The mesh holds
//! a handle to the **same** material asset the inspector edits (not a copy), so
//! [`InspectorCommand::SetParam`](crate::InspectorCommand) shows up in the preview on the next
//! frame. The Materials panel shows the image in a `ViewportNode`.
//!
//! [`InspectorCommand::PreviewMaterial`](crate::InspectorCommand) selects the material (`None`
//! hides the preview). The scene is only built on the first request, and the camera is inactive
//! while nothing is previewed, so it costs nothing until the Materials panel is open.

use bevy::asset::UntypedAssetId;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::view::{DebandDither, Msaa};
use prism_gpu::TextureFormat;

/// The render layer of the preview scene (camera, mesh and light).
pub const PREVIEW_LAYER: usize = 30;

/// Initial size (px) of the preview image; a `ViewportNode` resizes it to the node.
pub const PREVIEW_SIZE: u32 = 256;

/// What the preview draws the material on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewScene {
    /// A UV sphere with tangents, lit by one directional light and a dim ambient.
    #[default]
    Sphere,
}

/// State of the preview.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PreviewStatus {
    /// Nothing is previewed (the camera is inactive).
    #[default]
    Hidden,
    /// The material is drawn.
    Showing,
    /// The material cannot be previewed; the text says why.
    Unsupported(String),
}

/// The preview scene and what it shows (see the [module](self)).
#[derive(Resource, Default, Debug)]
pub struct MaterialPreview {
    /// The material being previewed.
    pub material: Option<UntypedAssetId>,
    /// What it is drawn on.
    pub scene: PreviewScene,
    /// State.
    pub status: PreviewStatus,
    parts: Option<Parts>,
}

#[derive(Debug)]
struct Parts {
    camera: Entity,
    mesh: Entity,
    target: Handle<Image>,
}

impl MaterialPreview {
    /// The preview camera (after the first request).
    pub fn camera(&self) -> Option<Entity> {
        self.parts.as_ref().map(|p| p.camera)
    }

    /// The mesh entity the material is on.
    pub fn mesh(&self) -> Option<Entity> {
        self.parts.as_ref().map(|p| p.mesh)
    }

    /// The image the camera renders into.
    pub fn target(&self) -> Option<&Handle<Image>> {
        self.parts.as_ref().map(|p| &p.target)
    }
}

/// Marks the preview's entities.
#[derive(Component, Clone, Copy, Debug)]
pub struct PreviewEntity;

fn spawn_scene(world: &mut World, scene: PreviewScene) -> Parts {
    let layers = RenderLayers::layer(PREVIEW_LAYER);
    let target = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            PREVIEW_SIZE,
            PREVIEW_SIZE,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let mesh = match scene {
        PreviewScene::Sphere => {
            let mut m = Sphere::new(0.8).mesh().uv(64, 32);
            // Normal-mapped materials need tangents.
            let _ = m.generate_tangents();
            m
        }
    };
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let camera = world
        .spawn((
            Camera3d::default(),
            Camera {
                // Before the cameras of the game and of the UI.
                order: -100,
                clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.1, 0.12)),
                is_active: false,
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget {
                handle: target.clone(),
                scale_factor: 1.0,
            }),
            Msaa::Off,
            DebandDither::Disabled,
            AmbientLight {
                color: Color::WHITE,
                brightness: 250.0,
                ..default()
            },
            // The preview does not repeat the game's per-view compute (`#[view]` culling).
            prism_compute::NoPrismViewJobs,
            layers.clone(),
            Transform::from_xyz(0.0, 0.0, 2.3).looking_at(Vec3::ZERO, Vec3::Y),
            PreviewEntity,
            Name::new("prism_inspector: preview camera"),
        ))
        .id();
    let mesh = world
        .spawn((
            Mesh3d(mesh),
            Transform::IDENTITY,
            layers.clone(),
            PreviewEntity,
            Name::new("prism_inspector: preview mesh"),
        ))
        .id();
    world.spawn((
        DirectionalLight {
            illuminance: 9_000.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(2.0, 3.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        layers,
        PreviewEntity,
        Name::new("prism_inspector: preview light"),
    ));
    Parts {
        camera,
        mesh,
        target,
    }
}

/// [`InspectorCommand::PreviewMaterial`](crate::InspectorCommand): previews `material` (`None`
/// hides the preview).
pub(crate) fn set_preview(world: &mut World, material: Option<UntypedAssetId>) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    match material {
        None => {
            p.material = None;
            p.status = PreviewStatus::Hidden;
        }
        Some(id) => {
            if p.parts.is_none() {
                p.parts = Some(spawn_scene(world, p.scene));
            }
            let mesh = p.parts.as_ref().map(|x| x.mesh).expect("built above");
            let current = p.material == Some(id) && p.status == PreviewStatus::Showing;
            if !current {
                p.material = Some(id);
                let is_2d = prism_asset::is_2d_material(world, id);
                p.status = match prism_asset::strong_handle(world, id) {
                    _ if is_2d => PreviewStatus::Unsupported(
                        "no preview for 2D materials (the preview scene is 3D)".into(),
                    ),
                    None => PreviewStatus::Unsupported(
                        "no preview: the material does not exist or its type is not registered \
                         (add_surface_material_asset)"
                            .into(),
                    ),
                    Some(h) => match prism_asset::swap_mesh_material(world, mesh, h) {
                        Ok(()) => PreviewStatus::Showing,
                        Err(e) => PreviewStatus::Unsupported(format!("no preview: {e}")),
                    },
                };
            }
        }
    }
    if let Some(parts) = &p.parts {
        let active = p.status == PreviewStatus::Showing;
        if let Some(mut c) = world.get_mut::<Camera>(parts.camera)
            && c.is_active != active
        {
            c.is_active = active;
        }
    }
    world.insert_resource(p);
}
