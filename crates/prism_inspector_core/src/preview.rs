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

use bevy::asset::{RenderAssetUsages, UntypedAssetId};
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, ImageRenderTarget, RenderTarget};
use bevy::ecs::message::MessageCursor;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::view::{DebandDither, Msaa};
use prism_bevy_compat::render::{Extent3d, TextureDimension};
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

    /// The scene a name in a `.pgraph` (`preview: (mesh: Cube)`) stands for.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.label() == name)
    }

    fn mesh(self) -> Mesh {
        let mut m = match self {
            Self::Sphere => upright(Sphere::new(0.72).mesh().uv(64, 32)),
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
    /// Only a strong ambient light: no shading to read the surface by, the colors as they are.
    Flat,
}

impl PreviewLight {
    /// Every preset, in the order of the picker.
    pub const ALL: [PreviewLight; 4] = [Self::Studio, Self::Sun, Self::Rim, Self::Flat];

    /// The name in the picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Studio => "Studio",
            Self::Sun => "Sun",
            Self::Rim => "Rim",
            Self::Flat => "Flat",
        }
    }

    /// The preset a name in a `.pgraph` (`preview: (lighting: Rim)`) stands for.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.label() == name)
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
            Self::Flat => (Vec3::new(2.0, 3.0, 4.0), 0.0, Color::WHITE, 2_600.0),
        }
    }
}

/// What is behind the mesh in the main preview of the graph workspace (§4.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewBackground {
    /// The editor's dark surface (the clear color comes from [`PreviewStyle`]).
    #[default]
    Dark,
    /// A light gray.
    Light,
    /// A checkerboard: to see through an alpha.
    Checker,
    /// A vertical gradient.
    Gradient,
}

impl PreviewBackground {
    /// Every background, in the order of the picker.
    pub const ALL: [PreviewBackground; 4] =
        [Self::Dark, Self::Light, Self::Checker, Self::Gradient];

    /// The name in the picker and in the file.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Checker => "Checker",
            Self::Gradient => "Gradient",
        }
    }

    /// The background a name in a `.pgraph` (`preview: (background: Checker)`) stands for.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.label() == name)
    }
}

/// The colors the preview scenes are drawn on, set by the inspector from its theme (this crate
/// has no UI and no theme, prism-az1.31): the clear color of the material preview, of the main
/// preview's dark background and of the thumbnails' atlas. The defaults are for an app that has
/// no inspector UI.
#[derive(Resource, Clone, Copy, Debug)]
pub struct PreviewStyle {
    /// The dark background.
    pub clear: Color,
    /// The light background.
    pub light: Color,
    /// The two squares of the checkerboard (sRGB bytes).
    pub checker: [[u8; 3]; 2],
    /// The top and the bottom of the gradient (sRGB bytes).
    pub gradient: [[u8; 3]; 2],
}

impl Default for PreviewStyle {
    fn default() -> Self {
        Self {
            clear: Color::linear_rgb(0.0100, 0.0100, 0.0127),
            light: Color::linear_rgb(0.70, 0.71, 0.74),
            checker: [[40, 43, 50], [52, 56, 64]],
            gradient: [[58, 64, 78], [20, 22, 28]],
        }
    }
}

/// Distance of the preview camera from the mesh.
pub const PREVIEW_DISTANCE: f32 = 2.3;

/// The largest pitch of the orbit (radians): the camera never goes over the pole.
pub const MAX_PITCH: f32 = 1.4;

/// How close and how far the wheel brings the preview camera.
pub const DISTANCE_RANGE: (f32, f32) = (1.3, 5.0);

/// The preview camera's transform for an orbit of `yaw` and `pitch` radians around the mesh.
pub fn orbit_transform(yaw: f32, pitch: f32) -> Transform {
    orbit_transform_at(yaw, pitch, PREVIEW_DISTANCE)
}

/// [`orbit_transform`] at a given distance.
pub fn orbit_transform_at(yaw: f32, pitch: f32, distance: f32) -> Transform {
    let pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
    let p = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    ) * distance;
    Transform::from_translation(p).looking_at(Vec3::ZERO, Vec3::Y)
}

/// Frames the camera stays on after a change, in a preview that renders on demand (§7.1).
pub const AWAKE_FRAMES: u32 = 24;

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

/// Bevy's `SphereMeshBuilder::uv` puts the poles on the Z axis, so the camera in front of the
/// mesh looks straight down a pole (a brick texture turns into rings and wedges). This turns the
/// mesh so the poles are on Y, as a material test sphere is seen.
pub fn upright(mesh: Mesh) -> Mesh {
    mesh.rotated_by(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
}

/// The preview scene and what it shows (see the [module](self)).
#[derive(Resource, Debug)]
pub struct MaterialPreview {
    /// The material being previewed.
    pub material: Option<UntypedAssetId>,
    /// What it is drawn on.
    pub scene: PreviewScene,
    /// The light preset.
    pub light: PreviewLight,
    /// The orbit of the camera around the mesh: `(yaw, pitch)` in radians, `(0, 0)` in front.
    pub orbit: Vec2,
    /// What is behind the mesh.
    pub background: PreviewBackground,
    /// The camera's distance from the mesh (the wheel).
    pub distance: f32,
    /// State.
    pub status: PreviewStatus,
    /// Render on demand (§7.1): the camera is on for [`AWAKE_FRAMES`] after a change or while the
    /// preview is orbited, and off otherwise. The graph workspace's main preview sets it.
    pub on_demand: bool,
    awake: u32,
    parts: Option<Parts>,
}

impl Default for MaterialPreview {
    fn default() -> Self {
        Self {
            material: None,
            scene: PreviewScene::default(),
            light: PreviewLight::default(),
            orbit: Vec2::ZERO,
            background: PreviewBackground::default(),
            distance: PREVIEW_DISTANCE,
            status: PreviewStatus::default(),
            on_demand: false,
            awake: 0,
            parts: None,
        }
    }
}

#[derive(Debug)]
struct Parts {
    camera: Entity,
    mesh: Entity,
    light: Entity,
    backdrop: Entity,
    target: Handle<Image>,
}

impl MaterialPreview {
    /// Something the preview shows changed: an on-demand preview draws for [`AWAKE_FRAMES`].
    pub fn wake(&mut self) {
        self.awake = AWAKE_FRAMES;
    }

    /// Frames left before an on-demand preview goes off.
    pub fn awake_frames(&self) -> u32 {
        self.awake
    }

    /// The preview's backdrop entity (a quad behind the mesh, shown for the checker and the
    /// gradient).
    pub fn backdrop(&self) -> Option<Entity> {
        self.parts.as_ref().map(|p| p.backdrop)
    }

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

/// A tiny image for the backdrop: repeated and unfiltered for the checkerboard, stretched and
/// smooth for the gradient.
fn backdrop_image(bg: PreviewBackground, style: &PreviewStyle) -> Image {
    let (w, h, data, sampler): (u32, u32, Vec<u8>, ImageSampler) = match bg {
        PreviewBackground::Checker => {
            let [a, b] = style.checker;
            (
                2,
                2,
                vec![
                    a[0], a[1], a[2], 255, b[0], b[1], b[2], 255, b[0], b[1], b[2], 255, a[0],
                    a[1], a[2], 255,
                ],
                ImageSampler::Descriptor(ImageSamplerDescriptor {
                    address_mode_u: ImageAddressMode::Repeat,
                    address_mode_v: ImageAddressMode::Repeat,
                    ..ImageSamplerDescriptor::nearest()
                }),
            )
        }
        _ => {
            let [top, bottom] = style.gradient;
            let n = 64u32;
            let mut data = Vec::with_capacity(n as usize * 4);
            for y in 0..n {
                let t = y as f32 / (n - 1) as f32;
                for c in 0..3 {
                    let v = top[c] as f32 * (1.0 - t) + bottom[c] as f32 * t;
                    data.push(v.round() as u8);
                }
                data.push(255);
            }
            (
                1,
                n,
                data,
                ImageSampler::Descriptor(ImageSamplerDescriptor::linear()),
            )
        }
    };
    let mut image = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    image.sampler = sampler;
    image
}

/// The clear color and the backdrop a background is drawn with.
fn background_parts(
    world: &mut World,
    bg: PreviewBackground,
) -> (Color, Option<Handle<StandardMaterial>>) {
    let style = world
        .get_resource::<PreviewStyle>()
        .copied()
        .unwrap_or_default();
    match bg {
        PreviewBackground::Dark => (style.clear, None),
        PreviewBackground::Light => (style.light, None),
        PreviewBackground::Checker | PreviewBackground::Gradient => {
            let image = world
                .resource_mut::<Assets<Image>>()
                .add(backdrop_image(bg, &style));
            let uv = if bg == PreviewBackground::Checker {
                Vec2::splat(10.0)
            } else {
                Vec2::ONE
            };
            let m = world
                .resource_mut::<Assets<StandardMaterial>>()
                .add(StandardMaterial {
                    base_color_texture: Some(image),
                    unlit: true,
                    uv_transform: bevy::math::Affine2::from_scale(uv),
                    ..default()
                });
            (style.clear, Some(m))
        }
    }
}

fn spawn_scene(
    world: &mut World,
    scene: PreviewScene,
    light: PreviewLight,
    orbit: Vec2,
    distance: f32,
    background: PreviewBackground,
) -> Parts {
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
    let (clear, backdrop_material) = background_parts(world, background);
    let camera = world
        .spawn((
            Camera3d::default(),
            Camera {
                // Before the cameras of the game and of the UI.
                order: -100,
                clear_color: ClearColorConfig::Custom(clear),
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
            orbit_transform_at(orbit.x, orbit.y, distance),
            PreviewEntity,
            Name::new("prism_inspector: preview camera"),
        ))
        .id();
    // The backdrop is a big quad facing the camera, a child of it (so it follows the orbit).
    let backdrop_mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(24.0, 24.0).mesh().build());
    let backdrop = {
        let mut e = world.spawn((
            Mesh3d(backdrop_mesh),
            Transform::from_xyz(0.0, 0.0, -9.0),
            if backdrop_material.is_some() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            },
            layers.clone(),
            PreviewEntity,
            ChildOf(camera),
            Name::new("prism_inspector: preview backdrop"),
        ));
        if let Some(m) = backdrop_material {
            e.insert(MeshMaterial3d(m));
        }
        e.id()
    };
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
        backdrop,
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
                p.parts = Some(spawn_scene(
                    world,
                    p.scene,
                    p.light,
                    p.orbit,
                    p.distance,
                    p.background,
                ));
            }
            let mesh = p.parts.as_ref().map(|x| x.mesh).expect("built above");
            let current = p.material == Some(id) && p.status == PreviewStatus::Showing;
            if !current {
                p.wake();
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
        p.wake();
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
        p.wake();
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
        p.wake();
        p.orbit = orbit;
        if let Some(parts) = &p.parts
            && let Ok(mut e) = world.get_entity_mut(parts.camera)
        {
            e.insert(orbit_transform_at(orbit.x, orbit.y, p.distance));
        }
    }
    world.insert_resource(p);
}

/// [`InspectorCommand::PreviewDolly`](crate::InspectorCommand): the camera's distance from the
/// mesh, clamped to [`DISTANCE_RANGE`].
pub(crate) fn set_dolly(world: &mut World, distance: f32) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    let distance = distance.clamp(DISTANCE_RANGE.0, DISTANCE_RANGE.1);
    if (p.distance - distance).abs() > 1e-4 {
        p.wake();
        p.distance = distance;
        if let Some(parts) = &p.parts
            && let Ok(mut e) = world.get_entity_mut(parts.camera)
        {
            e.insert(orbit_transform_at(p.orbit.x, p.orbit.y, distance));
        }
    }
    world.insert_resource(p);
}

/// [`InspectorCommand::PreviewOnDemand`](crate::InspectorCommand).
pub(crate) fn set_on_demand(world: &mut World, on: bool) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    if p.on_demand != on {
        p.on_demand = on;
        if on {
            p.wake();
        }
    }
    world.insert_resource(p);
}

/// [`InspectorCommand::PreviewWake`](crate::InspectorCommand).
pub(crate) fn wake(world: &mut World) {
    if let Some(mut p) = world.get_resource_mut::<MaterialPreview>() {
        p.wake();
    }
}

/// [`InspectorCommand::PreviewBackground`](crate::InspectorCommand): another background.
pub(crate) fn set_background(world: &mut World, background: PreviewBackground) {
    let mut p = world
        .remove_resource::<MaterialPreview>()
        .unwrap_or_default();
    if p.background != background {
        p.wake();
        p.background = background;
        if let Some(parts) = &p.parts {
            let (clear, material) = background_parts(world, background);
            if let Ok(mut c) = world.get_entity_mut(parts.camera)
                && let Some(mut cam) = c.get_mut::<Camera>()
            {
                cam.clear_color = ClearColorConfig::Custom(clear);
            }
            if let Ok(mut b) = world.get_entity_mut(parts.backdrop) {
                match material {
                    Some(m) => {
                        b.insert((MeshMaterial3d(m), Visibility::Inherited));
                    }
                    None => {
                        b.remove::<MeshMaterial3d<StandardMaterial>>();
                        b.insert(Visibility::Hidden);
                    }
                }
            }
        }
    }
    world.insert_resource(p);
}

/// Where `drive_camera` is in the asset events of the two kinds of material.
type AssetCursors = (
    MessageCursor<AssetEvent<prism_asset::DynamicSurfaceMaterial>>,
    MessageCursor<AssetEvent<StandardMaterial>>,
);

fn moved_dyn(e: &AssetEvent<prism_asset::DynamicSurfaceMaterial>) -> bool {
    matches!(e, AssetEvent::Modified { .. } | AssetEvent::Added { .. })
}

fn moved_std(e: &AssetEvent<StandardMaterial>) -> bool {
    matches!(e, AssetEvent::Modified { .. } | AssetEvent::Added { .. })
}

/// Decides whether the preview camera is on. A preview that is not on demand follows its status
/// (the Materials panel's); one that is draws for [`AWAKE_FRAMES`] after anything woke it, and the
/// frames count down here. Asset changes (a value of the material, a rebuilt graph) wake it.
pub(crate) fn drive_camera(
    mut preview: ResMut<MaterialPreview>,
    dynamic: Option<Res<Messages<AssetEvent<prism_asset::DynamicSurfaceMaterial>>>>,
    standard: Option<Res<Messages<AssetEvent<StandardMaterial>>>>,
    mut cursors: Local<AssetCursors>,
    mut cameras: Query<&mut Camera, With<PreviewEntity>>,
) {
    let showing = preview.status == PreviewStatus::Showing;
    // A value or a rebuilt material (an asset event; `Assets::is_changed` is true every frame,
    // the events are the only quiet signal). An app without the asset has no events to read.
    let changed = dynamic
        .as_ref()
        .is_some_and(|m| cursors.0.read(m).any(moved_dyn))
        | standard
            .as_ref()
            .is_some_and(|m| cursors.1.read(m).any(moved_std));
    if preview.on_demand && showing && changed && preview.awake < AWAKE_FRAMES {
        preview.awake = AWAKE_FRAMES;
    }
    let on = showing && (!preview.on_demand || preview.awake > 0);
    if preview.on_demand && preview.awake > 0 {
        preview.awake -= 1;
    }
    if let Some(parts) = &preview.parts
        && let Ok(mut c) = cameras.get_mut(parts.camera)
        && c.is_active != on
    {
        c.is_active = on;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A preview camera in front of the sphere (on +Z) must not look down a pole: Bevy's UV sphere
    /// has them on Z, so the mesh is turned (`upright`). The top row of the UVs is at the top, and
    /// on the front half the U coordinate runs across the width.
    #[test]
    fn the_preview_sphere_has_its_poles_on_y_and_its_uvs_run_across_the_front() {
        let m = PreviewScene::Sphere.mesh();
        let pos: Vec<[f32; 3]> = m
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|a| a.as_float3())
            .expect("positions")
            .to_vec();
        let uv: Vec<[f32; 2]> = match m.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(bevy::mesh::VertexAttributeValues::Float32x2(v)) => v.clone(),
            other => panic!("uvs: {other:?}"),
        };
        let r = 0.72;
        for (p, t) in pos.iter().zip(&uv) {
            if t[1] == 0.0 {
                assert!(
                    (p[1] - r).abs() < 1e-4,
                    "the top row is the north pole: {p:?}"
                );
            }
            if t[1] == 1.0 {
                assert!(
                    (p[1] + r).abs() < 1e-4,
                    "the bottom row is the south pole: {p:?}"
                );
            }
        }
        // The equator row, the half that faces the camera: U is monotonic in X.
        let mut front: Vec<(f32, f32)> = pos
            .iter()
            .zip(&uv)
            .filter(|(p, t)| (t[1] - 0.5).abs() < 1e-4 && p[2] > 0.0)
            .map(|(p, t)| (p[0], t[0]))
            .collect();
        front.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(
            front.len() >= 30,
            "half of the 64 sectors face the camera: {}",
            front.len()
        );
        let up = front.windows(2).all(|w| w[1].1 >= w[0].1);
        let down = front.windows(2).all(|w| w[1].1 <= w[0].1);
        assert!(
            up || down,
            "U runs across the front of the sphere: {front:?}"
        );
        let span = (front.last().unwrap().1 - front[0].1).abs();
        assert!(span > 0.4, "the front half covers about half of U: {span}");
    }
}
