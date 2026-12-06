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

/// What the preview draws the material on (the mesh picker of the Materials panel).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewScene {
    /// A UV sphere with tangents, lit by one directional light and a dim ambient.
    #[default]
    Sphere,
    /// A cube (hard edges, the UVs of a box).
    Cube,
    /// A flat square facing the camera (for tiling materials and normal maps).
    Plane,
    /// A torus (curvature in two directions).
    Torus,
}

impl PreviewScene {
    /// Every mesh, in the order of the picker.
    pub const ALL: [PreviewScene; 4] = [Self::Sphere, Self::Cube, Self::Plane, Self::Torus];

    /// The name in the picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Sphere => "Sphere",
            Self::Cube => "Cube",
            Self::Plane => "Plane",
            Self::Torus => "Torus",
        }
    }

    fn mesh(self) -> Mesh {
        let mut m = match self {
            Self::Sphere => Sphere::new(0.72).mesh().uv(64, 32),
            Self::Cube => Cuboid::new(1.0, 1.0, 1.0).mesh().build(),
            Self::Plane => Rectangle::new(1.5, 1.5).mesh().build(),
            Self::Torus => Torus::new(0.3, 0.72)
                .mesh()
                .minor_resolution(32)
                .major_resolution(64)
                .build(),
        };
        // Normal-mapped materials need tangents.
        let _ = m.generate_tangents();
        m
    }
}

/// The light of the preview (the "Studio" chip of the card).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewLight {
    /// A key light from the upper right and a dim ambient.
    #[default]
    Studio,
    /// A warm, strong light from the side and almost no ambient.
    Sun,
    /// A light from behind the object: the silhouette and the grazing response.
    Rim,
}

impl PreviewLight {
    /// Every preset, in the order of the picker.
    pub const ALL: [PreviewLight; 3] = [Self::Studio, Self::Sun, Self::Rim];

    /// The name in the picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Studio => "Studio",
            Self::Sun => "Sun",
            Self::Rim => "Rim",
        }
    }

    /// `(position, illuminance, color, ambient)`.
    fn setup(self) -> (Vec3, f32, Color, f32) {
        match self {
            Self::Studio => (Vec3::new(2.0, 3.0, 4.0), 9_000.0, Color::WHITE, 250.0),
            Self::Sun => (
                Vec3::new(4.0, 2.0, 1.5),
                20_000.0,
                Color::srgb(1.0, 0.94, 0.82),
                60.0,
            ),
            Self::Rim => (Vec3::new(-2.5, 2.0, -3.5), 14_000.0, Color::WHITE, 140.0),
        }
    }
}

/// Distance of the preview camera from the mesh.
pub const PREVIEW_DISTANCE: f32 = 2.3;

/// The largest pitch of the orbit (radians): the camera never goes over the pole.
pub const MAX_PITCH: f32 = 1.4;

/// The preview camera's transform for an orbit of `yaw` and `pitch` radians around the mesh.
pub fn orbit_transform(yaw: f32, pitch: f32) -> Transform {
    let pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
    let p = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    ) * PREVIEW_DISTANCE;
    Transform::from_translation(p).looking_at(Vec3::ZERO, Vec3::Y)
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
    /// The light preset.
    pub light: PreviewLight,
    /// The orbit of the camera around the mesh: `(yaw, pitch)` in radians, `(0, 0)` in front.
    pub orbit: Vec2,
    /// State.
    pub status: PreviewStatus,
    parts: Option<Parts>,
}

#[derive(Debug)]
struct Parts {
    camera: Entity,
    mesh: Entity,
    light: Entity,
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

fn spawn_scene(world: &mut World, scene: PreviewScene, light: PreviewLight, orbit: Vec2) -> Parts {
    let (light_pos, illuminance, light_color, ambient) = light.setup();
    let layers = RenderLayers::layer(PREVIEW_LAYER);
    let target = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            PREVIEW_SIZE,
            PREVIEW_SIZE,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let mesh = world.resource_mut::<Assets<Mesh>>().add(scene.mesh());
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
                brightness: ambient,
                ..default()
            },
            // The preview does not repeat the game's per-view compute (`#[view]` culling).
            prism_compute::NoPrismViewJobs,
            layers.clone(),
            orbit_transform(orbit.x, orbit.y),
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
    let light = world
        .spawn((
            DirectionalLight {
                illuminance,
                color: light_color,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(light_pos).looking_at(Vec3::ZERO, Vec3::Y),
            layers,
            PreviewEntity,
            Name::new("prism_inspector: preview light"),
        ))
        .id();
    Parts {
        camera,
        mesh,
        light,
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
                p.parts = Some(spawn_scene(world, p.scene, p.light, p.orbit));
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

/// [`InspectorCommand::PreviewScene`](crate::InspectorCommand): draws the material on another
/// mesh. Before the scene exists the choice is only remembered.
pub(crate) fn set_scene(world: &mut World, scene: PreviewScene) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    if p.scene != scene {
        p.scene = scene;
        if let Some(parts) = &p.parts {
            let mesh = world.resource_mut::<Assets<Mesh>>().add(scene.mesh());
            if let Ok(mut e) = world.get_entity_mut(parts.mesh) {
                e.insert(Mesh3d(mesh));
            }
        }
    }
    world.insert_resource(p);
}

/// [`InspectorCommand::PreviewLight`](crate::InspectorCommand): another light preset.
pub(crate) fn set_light(world: &mut World, light: PreviewLight) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    if p.light != light {
        p.light = light;
        if let Some(parts) = &p.parts {
            let (pos, illuminance, color, ambient) = light.setup();
            if let Ok(mut e) = world.get_entity_mut(parts.light) {
                e.insert(Transform::from_translation(pos).looking_at(Vec3::ZERO, Vec3::Y));
                if let Some(mut d) = e.get_mut::<DirectionalLight>() {
                    d.illuminance = illuminance;
                    d.color = color;
                }
            }
            if let Ok(mut e) = world.get_entity_mut(parts.camera)
                && let Some(mut a) = e.get_mut::<AmbientLight>()
            {
                a.brightness = ambient;
            }
        }
    }
    world.insert_resource(p);
}

/// [`InspectorCommand::PreviewOrbit`](crate::InspectorCommand): puts the camera at `yaw` and
/// `pitch` (radians) around the mesh; the pitch is clamped to [`MAX_PITCH`].
pub(crate) fn set_orbit(world: &mut World, yaw: f32, pitch: f32) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    let orbit = Vec2::new(yaw, pitch.clamp(-MAX_PITCH, MAX_PITCH));
    if p.orbit != orbit {
        p.orbit = orbit;
        if let Some(parts) = &p.parts
            && let Ok(mut e) = world.get_entity_mut(parts.camera)
        {
            e.insert(orbit_transform(orbit.x, orbit.y));
        }
    }
    world.insert_resource(p);
}
