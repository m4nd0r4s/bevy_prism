//! 2D preview (`2d` feature, Phase 5 §6.1, prism-0cz.35): fixed scenes in an offscreen `Camera2d`
//! for the goldens of `SurfaceMaterial2d`, `SpriteSurface` and post-processing in `Core2d`.
//!
//! Like the 3D [`preview`](crate::preview): [`GpuTestContext::render_preview_2d`] builds the
//! scene, calls the test's `spawn` with the [`PreviewAnchors2d`], waits for the pipelines,
//! captures until two consecutive captures are equal and despawns everything. The camera is
//! orthographic with 1 world unit = 1 target pixel, centered on the origin, `Tonemapping::None`,
//! `Msaa::Off` and `DebandDither::Disabled`; the background is
//! [`PreviewSettings2d::clear_color`].

use bevy::asset::RenderAssetUsages;
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::ImageSampler;
use bevy::prelude::*;
use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};

use crate::GpuTestContext;
use crate::golden::Rgba8Image;
use crate::preview::{PreviewEntity, PreviewPost, new_entities};

/// Fixed 2D preview scenes. The target is square ([`PreviewSettings2d::size`]); anchors are in
/// pixels, with the origin at the center.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewScene2d {
    /// One anchor at the center (the test draws a quad of [`PreviewAnchors2d::quad_size`]).
    Quad,
    /// Three anchors side by side (`x = -size/3, 0, size/3`), for sprites or quads.
    SpriteRow,
    /// One anchor at the center; the test uses [`PreviewAnchors2d::atlas`] (2×2 frames of
    /// different colors) with [`PreviewAnchors2d::atlas_layout`].
    Atlas,
}

impl PreviewScene2d {
    fn anchors(self, size: f32) -> Vec<Transform> {
        match self {
            Self::Quad | Self::Atlas => vec![Transform::IDENTITY],
            Self::SpriteRow => [-1.0, 0.0, 1.0]
                .iter()
                .map(|k| Transform::from_xyz(k * size / 3.0, 0.0, 0.0))
                .collect(),
        }
    }
}

/// Configuration of the 2D preview.
#[derive(Clone, Debug)]
pub struct PreviewSettings2d {
    /// Target size (default 128×128).
    pub size: UVec2,
    /// Background color (default dark gray `srgb(0.1, 0.1, 0.12)`).
    pub clear_color: Color,
    /// Tonemapping (default `None`).
    pub tonemapping: Tonemapping,
    /// Extra frames after the pipelines are ready.
    pub frames: u32,
    /// Post-processing components on the `Camera2d` ([`Self::post`]).
    pub post: PreviewPost,
}

impl Default for PreviewSettings2d {
    fn default() -> Self {
        Self {
            size: UVec2::new(128, 128),
            clear_color: Color::srgb(0.1, 0.1, 0.12),
            tonemapping: Tonemapping::None,
            frames: 2,
            post: PreviewPost::default(),
        }
    }
}

impl PreviewSettings2d {
    /// Adds `bundle` to the preview's 2D camera (post-processing effects).
    pub fn post<B: Bundle + Clone>(mut self, bundle: B) -> Self {
        self.post.push(bundle);
        self
    }
}

/// What the `spawn` of [`GpuTestContext::render_preview_2d_with`] receives.
#[derive(Clone, Debug)]
pub struct PreviewAnchors2d {
    /// Where to put the test objects (depends on the [`PreviewScene2d`]).
    pub transforms: Vec<Transform>,
    /// Suggested side of a quad/sprite (a quarter of the target).
    pub quad_size: f32,
    /// `Rectangle` of side [`Self::quad_size`] for `Mesh2d` (with UVs).
    pub quad: Handle<Mesh>,
    /// 4×4 white image (sRGB, nearest), for tinted sprites.
    pub white: Handle<Image>,
    /// 32×32 atlas with 2×2 frames of 16×16 (nearest): 0 red, 1 green, 2 blue, 3 yellow
    /// (reading order, top to bottom); each frame has its top-left texel white, so `flip` is
    /// visible.
    pub atlas: Handle<Image>,
    /// 2×2 layout of [`Self::atlas`].
    pub atlas_layout: Handle<TextureAtlasLayout>,
}

impl GpuTestContext {
    /// Renders `scene` with [`PreviewSettings2d::default`]; `spawn` places the test objects.
    pub fn render_preview_2d(
        &mut self,
        scene: PreviewScene2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> Rgba8Image {
        self.render_preview_2d_with(scene, &PreviewSettings2d::default(), spawn)
    }

    /// Renders `scene` with `settings`; everything `spawn` creates is despawned at the end.
    /// Panics if any pipeline fails or if the scene does not stabilize.
    pub fn render_preview_2d_with(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> Rgba8Image {
        let target = self.setup_preview_2d(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        self.teardown_preview();
        image
    }

    /// Like [`Self::render_preview_2d_with`], and runs `probe` with the scene still built (to
    /// read the render world, e.g. the 2D phase's batches).
    pub fn render_preview_2d_probe<R>(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
        probe: impl FnOnce(&mut GpuTestContext) -> R,
    ) -> (Rgba8Image, R) {
        let target = self.setup_preview_2d(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        let r = probe(self);
        self.teardown_preview();
        (image, r)
    }

    /// Builds `scene` like [`Self::render_preview_2d_with`] and keeps it: capture with
    /// [`Self::preview_capture`] (also while changing assets, reading debug reports, ...) and
    /// close it with [`Self::preview_end`]. The 2D camera is the only `Camera2d`.
    pub fn preview_begin_2d(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> crate::PreviewSession {
        let before: std::collections::HashSet<Entity> =
            self.world().iter_entities().map(|e| e.id()).collect();
        let target = self.setup_preview_2d(scene, settings, spawn);
        crate::PreviewSession::new(target, settings.frames, before)
    }

    fn setup_preview_2d(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> Handle<Image> {
        let world = self.world_mut();
        let size = settings.size.x.min(settings.size.y) as f32;
        let quad_size = size / 4.0;
        let (target, white, atlas) = {
            let mut images = world.resource_mut::<Assets<Image>>();
            (
                images.add(Image::new_target_texture(
                    settings.size.x,
                    settings.size.y,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                )),
                images.add(solid_image(4, [255, 255, 255, 255])),
                images.add(atlas_image()),
            )
        };
        let atlas_layout =
            world
                .resource_mut::<Assets<TextureAtlasLayout>>()
                .add(TextureAtlasLayout::from_grid(
                    UVec2::splat(16),
                    2,
                    2,
                    None,
                    None,
                ));
        let quad = world
            .resource_mut::<Assets<Mesh>>()
            .add(Rectangle::new(quad_size, quad_size));
        let mut cam = world.spawn((
            PreviewEntity,
            Camera2d,
            Camera {
                clear_color: ClearColorConfig::Custom(settings.clear_color),
                ..default()
            },
            RenderTarget::Image(target.clone().into()),
            settings.tonemapping,
            DebandDither::Disabled,
            Msaa::Off,
        ));
        settings.post.apply(&mut cam);

        let anchors = PreviewAnchors2d {
            transforms: scene.anchors(size),
            quad_size,
            quad,
            white,
            atlas,
            atlas_layout,
        };
        let before: std::collections::HashSet<Entity> =
            world.iter_entities().map(|e| e.id()).collect();
        spawn(world, &anchors);
        world.flush();
        for e in new_entities(world, &before) {
            world.entity_mut(e).insert(PreviewEntity);
        }
        target
    }
}

fn rgba_image(w: u32, h: u32, texels: Vec<u8>) -> Image {
    let mut img = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    img
}

fn solid_image(n: u32, rgba: [u8; 4]) -> Image {
    rgba_image(n, n, rgba.repeat((n * n) as usize))
}

/// 32×32, 16×16 frames: red, green / blue, yellow; texel (0,0) of each frame is white.
fn atlas_image() -> Image {
    const COLORS: [[u8; 4]; 4] = [
        [220, 40, 40, 255],
        [40, 200, 60, 255],
        [40, 70, 220, 255],
        [230, 210, 40, 255],
    ];
    let mut texels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32u32 {
        for x in 0..32u32 {
            let frame = (y / 16) * 2 + x / 16;
            let corner = x % 16 == 0 && y % 16 == 0;
            let c = if corner {
                [255, 255, 255, 255]
            } else {
                COLORS[frame as usize]
            };
            texels.extend_from_slice(&c);
        }
    }
    rgba_image(32, 32, texels)
}
