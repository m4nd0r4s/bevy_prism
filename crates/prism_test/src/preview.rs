//! Headless rendering of fixed scenes for material golden tests (`docs/phase-3-design.md` §6.1).
//!
//! [`GpuTestContext::render_preview_with`] builds a [`PreviewScene`] (floor, box in the
//! background, directional light and point light, both with shadows), calls the test's `spawn`
//! with the [`PreviewAnchors`] (where to put the test objects), waits for the pipelines to be
//! ready, captures the image (`Screenshot` of a `RenderTarget::Image`) and despawns everything,
//! so the same context can render the next variant (differential test).
//!
//! The wait does not use a fixed time: it runs frames until there are no pipelines queued in the
//! `PipelineCache` for several frames in a row, plus [`PreviewSettings::frames`], and only
//! accepts the capture when two consecutive captures are equal.
//!
//! Post-processing (Phase 5 §6.1): [`PreviewSettings::post`] inserts components on the preview
//! camera (a Bevy effect such as `Vignette`, or a Prism `PostProcessMaterial`); the 2D scene
//! lives in `preview2d` (`2d` feature).

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::core_pipeline::oit::OrderIndependentTransparencySettings;
use bevy::core_pipeline::prepass::{
    DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass,
};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::ImageSampler;
use bevy::pbr::{
    DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion, ScreenSpaceTransmission,
};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use prism_bevy_compat::render::render_resource::CachedPipelineState;
use prism_bevy_compat::render::{Extent3d, PipelineCache, TextureDimension, TextureFormat};
use prism_bevy_compat::schedule::RenderApp;

use crate::GpuTestContext;
use crate::golden::Rgba8Image;

/// Fixed preview scenes. All share the same set (12×12 gray floor, green box in the background,
/// directional light + orange point light, both with shadows, perspective camera looking at the
/// origin); only the anchors change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewScene {
    /// One anchor at the center, `y = 0.6`.
    Sphere,
    /// Three anchors side by side (`x = -1.5, 0, 1.5`; the middle one further forward).
    SpheresRow,
    /// Like [`Self::SpheresRow`]; the test uses [`PreviewAnchors::checker`] as an alpha mask.
    MaskedChecker,
    /// Three anchors that overlap in view (for transparency/OIT).
    OitStack,
    /// No anchors: just the set.
    Floor,
}

impl PreviewScene {
    fn anchors(self) -> Vec<Transform> {
        let at = |x, y, z| Transform::from_xyz(x, y, z);
        match self {
            Self::Sphere => vec![at(0.0, 0.6, 0.0)],
            Self::SpheresRow | Self::MaskedChecker => {
                vec![at(-1.5, 0.6, 0.0), at(0.0, 0.6, 0.6), at(1.5, 0.6, 0.0)]
            }
            Self::OitStack => vec![at(-0.45, 0.7, -0.6), at(0.0, 0.6, 0.0), at(0.45, 0.5, 0.6)],
            Self::Floor => vec![],
        }
    }
}

/// Prepasses of the preview camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrepassSet {
    /// `DepthPrepass`.
    pub depth: bool,
    /// `NormalPrepass`.
    pub normal: bool,
    /// `MotionVectorPrepass`.
    pub motion_vector: bool,
    /// `ScreenSpaceAmbientOcclusion` (requires depth + normal and `Msaa::Off`).
    pub ssao: bool,
}

impl PrepassSet {
    /// No prepass.
    pub const NONE: Self = Self {
        depth: false,
        normal: false,
        motion_vector: false,
        ssao: false,
    };
    /// Depth + normal prepass + SSAO (spike C's `forward` mode).
    pub const DEPTH_NORMAL_SSAO: Self = Self {
        depth: true,
        normal: true,
        motion_vector: false,
        ssao: true,
    };
    /// Depth + normal + motion vectors, without SSAO (what `bevy_prism::scene` and
    /// post-processing read; Phase 5 §3.1).
    pub const DEPTH_NORMAL_MOTION: Self = Self {
        depth: true,
        normal: true,
        motion_vector: true,
        ssao: false,
    };
}

type CameraInsert = Arc<dyn Fn(&mut EntityWorldMut) + Send + Sync>;

/// Components inserted on the preview camera after it is built (post-processing: `Vignette`,
/// `Bloom`, a `PostProcessMaterial`, ..). Built by [`PreviewSettings::post`].
#[derive(Clone, Default)]
pub struct PreviewPost(Vec<CameraInsert>);

impl PreviewPost {
    /// No components.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Inserts the components on `camera`, in the order they were requested.
    pub fn apply(&self, camera: &mut EntityWorldMut) {
        for f in &self.0 {
            f(camera);
        }
    }

    /// Appends `bundle` (cloned for each preview).
    pub fn push<B: Bundle + Clone>(&mut self, bundle: B) {
        self.0.push(Arc::new(move |e: &mut EntityWorldMut| {
            e.insert(bundle.clone());
        }));
    }
}

impl fmt::Debug for PreviewPost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PreviewPost({} inserts)", self.0.len())
    }
}

/// Configuration of the preview render.
#[derive(Clone, Debug)]
pub struct PreviewSettings {
    /// Image size (default 256×256).
    pub size: UVec2,
    /// Camera MSAA (default `Off`).
    pub msaa: Msaa,
    /// Camera prepasses.
    pub prepass: PrepassSet,
    /// Deferred: `DepthPrepass` + `DeferredPrepass` on the camera and
    /// `DefaultOpaqueRendererMethod::deferred()`.
    pub deferred: bool,
    /// `OrderIndependentTransparencySettings` on the camera (requires `Msaa::Off`).
    pub oit: bool,
    /// `ScreenSpaceTransmission` on the camera: specular transmission refracts the scene (without
    /// it, only the environment map).
    pub transmission: bool,
    /// Tonemapping (default `None`, so the comparison does not depend on the LUTs).
    pub tonemapping: Tonemapping,
    /// Extra frames after the pipelines are ready (stable shadows and SSAO).
    pub frames: u32,
    /// Post-processing components on the camera ([`Self::post`]).
    pub post: PreviewPost,
}

impl PreviewSettings {
    /// Adds `bundle` to the preview camera (post-processing effects). Can be called several
    /// times; components are inserted in call order.
    ///
    /// ```no_run
    /// use bevy::post_process::effect_stack::Vignette;
    /// use prism_test::PreviewSettings;
    ///
    /// let s = PreviewSettings::default().post(Vignette::default());
    /// assert!(!s.post.is_empty());
    /// ```
    pub fn post<B: Bundle + Clone>(mut self, bundle: B) -> Self {
        self.post.push(bundle);
        self
    }
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            size: UVec2::new(256, 256),
            msaa: Msaa::Off,
            prepass: PrepassSet::NONE,
            deferred: false,
            oit: false,
            transmission: false,
            tonemapping: Tonemapping::None,
            frames: 3,
            post: PreviewPost::default(),
        }
    }
}

/// What the `spawn` of [`GpuTestContext::render_preview_with`] receives.
#[derive(Clone, Debug)]
pub struct PreviewAnchors {
    /// Where to put the test objects (depends on the [`PreviewScene`]).
    pub transforms: Vec<Transform>,
    /// UV sphere of radius 0.6 (64×40).
    pub sphere: Handle<Mesh>,
    /// 8×8 RGBA8 sRGB texture (nearest filter): white with checkerboard alpha (0/255).
    pub checker: Handle<Image>,
}

/// Marks a preview's entities (despawned at the end).
#[derive(Component)]
pub(crate) struct PreviewEntity;

/// Consecutive frames with no queued pipelines to consider the scene ready.
const READY_STREAK: u32 = 4;
/// Minimum frames before checking the queue (the material must be prepared and specialized).
const MIN_FRAMES: u32 = 6;
/// Frame limit of a preview.
const MAX_FRAMES: u32 = 900;
/// A preview session opened by [`GpuTestContext::preview_begin`].
pub struct PreviewSession {
    target: Handle<Image>,
    frames: u32,
    before: std::collections::HashSet<Entity>,
}

impl PreviewSession {
    /// A session over `target` (2D preview, `preview2d`).
    #[cfg(feature = "2d")]
    pub(crate) fn new(
        target: Handle<Image>,
        frames: u32,
        before: std::collections::HashSet<Entity>,
    ) -> Self {
        Self {
            target,
            frames,
            before,
        }
    }
}

impl PreviewSession {
    /// The preview camera's target image.
    pub fn target(&self) -> &Handle<Image> {
        &self.target
    }
}

/// Extra captures until two consecutive ones are equal.
const MAX_CAPTURES: u32 = 6;

impl GpuTestContext {
    /// Renders `mat` at each anchor of `scene` (one sphere per anchor, the **same** material)
    /// with [`PreviewSettings::default`]. The `MaterialPlugin<M>` must be registered
    /// (`StandardMaterial` already is).
    pub fn render_material_preview<M: Material>(
        &mut self,
        mat: M,
        scene: PreviewScene,
    ) -> Rgba8Image {
        self.render_preview_with(scene, &PreviewSettings::default(), move |world, anchors| {
            let handle = world.resource_mut::<Assets<M>>().add(mat);
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(handle.clone()),
                    *t,
                ));
            }
        })
    }

    /// Renders `scene` with `settings`; `spawn` places the test objects (everything it spawns is
    /// despawned at the end). Panics if any pipeline fails or if the scene does not
    /// stabilize.
    pub fn render_preview_with(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
    ) -> Rgba8Image {
        let target = self.setup_preview(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        self.teardown_preview();
        image
    }

    /// Like [`Self::render_preview_with`], but runs `probe` with the scene still built, after the
    /// capture (to inspect the render world, e.g. count draw batches).
    pub fn render_preview_probe<R>(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
        probe: impl FnOnce(&mut GpuTestContext) -> R,
    ) -> (Rgba8Image, R) {
        let target = self.setup_preview(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        let r = probe(self);
        self.teardown_preview();
        (image, r)
    }

    /// Like [`Self::render_preview_with`], with two captures: the first with the scene built by
    /// `spawn`; then `between` runs (it may change the scene, e.g. spawn more objects; everything
    /// it spawns is despawned at the end) and the scene is captured again once it stabilizes.
    pub fn render_preview_twice(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
        between: impl FnOnce(&mut GpuTestContext),
    ) -> (Rgba8Image, Rgba8Image) {
        let target = self.setup_preview(scene, settings, spawn);
        let first = self.capture_stable(&target, settings.frames);
        let before: std::collections::HashSet<Entity> =
            self.world().iter_entities().map(|e| e.id()).collect();
        between(self);
        let world = self.world_mut();
        world.flush();
        let new = new_entities(world, &before);
        for e in new {
            world.entity_mut(e).insert(PreviewEntity);
        }
        let second = self.capture_stable(&target, settings.frames);
        self.teardown_preview();
        (first, second)
    }

    /// Opens a preview session: builds `scene` like [`Self::render_preview_with`], but leaves the
    /// scene built so the test can capture several times ([`Self::preview_capture`],
    /// [`Self::preview_capture_frames`]) while changing assets (hot reload, Phase 4). Close it with
    /// [`Self::preview_end`], which despawns the scene and everything spawned after it opened.
    pub fn preview_begin(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
    ) -> PreviewSession {
        let before: std::collections::HashSet<Entity> =
            self.world().iter_entities().map(|e| e.id()).collect();
        let target = self.setup_preview(scene, settings, spawn);
        PreviewSession {
            target,
            frames: settings.frames,
            before,
        }
    }

    /// Stable capture of the session (waits for the pipelines and two equal captures; panics if
    /// any pipeline is in error).
    pub fn preview_capture(&mut self, session: &PreviewSession) -> Rgba8Image {
        self.capture_stable(&session.target, session.frames)
    }

    /// One capture **per frame**, for `frames` consecutive frames (without waiting to stabilize):
    /// to assert that no frame went undrawn. Panics if a pipeline is in error in any of those
    /// frames.
    pub fn preview_capture_frames(
        &mut self,
        session: &PreviewSession,
        frames: u32,
    ) -> Vec<Rgba8Image> {
        let mut n = 0;
        self.preview_capture_until(session, frames, 0, |_| {
            n += 1;
            n >= frames
        })
    }

    /// One capture per frame until `done(world)` (checked after each frame) plus `extra`
    /// frames; at most `max_frames`. Panics if a pipeline ends up in error or if `done` never
    /// happens.
    pub fn preview_capture_until(
        &mut self,
        session: &PreviewSession,
        max_frames: u32,
        extra: u32,
        mut done: impl FnMut(&mut World) -> bool,
    ) -> Vec<Rgba8Image> {
        let slots: Arc<Mutex<Vec<Option<Image>>>> = Arc::default();
        let mut remaining: Option<u32> = None;
        let mut frames = 0;
        loop {
            let i = {
                let mut s = slots.lock().unwrap_or_else(PoisonError::into_inner);
                s.push(None);
                s.len() - 1
            };
            let sink = slots.clone();
            self.world_mut()
                .spawn(Screenshot::image(session.target.clone()))
                .observe(move |ev: On<ScreenshotCaptured>| {
                    sink.lock().unwrap_or_else(PoisonError::into_inner)[i] = Some(ev.image.clone());
                });
            self.update();
            frames += 1;
            self.waiting_pipelines();
            if remaining.is_none() && done(self.world_mut()) {
                remaining = Some(extra);
            }
            match remaining.as_mut() {
                Some(0) => break,
                Some(r) => *r -= 1,
                None => assert!(
                    frames < max_frames,
                    "prism_test: the per-frame capture condition did not happen in {max_frames} frames"
                ),
            }
        }
        self.update_until("the preview's per-frame captures", 240, |_| {
            slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .all(Option::is_some)
        });
        slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|i| Rgba8Image::from_image(i.as_ref().expect("capture")))
            .collect()
    }

    /// Closes the session: despawns the scene and everything spawned after
    /// [`Self::preview_begin`].
    pub fn preview_end(&mut self, session: PreviewSession) {
        let world = self.world_mut();
        let new = new_entities(world, &session.before);
        for e in new {
            if let Ok(mut e) = world.get_entity_mut(e) {
                e.insert(PreviewEntity);
            }
        }
        self.teardown_preview();
    }

    fn setup_preview(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
    ) -> Handle<Image> {
        let world = self.world_mut();
        world.insert_resource(if settings.deferred {
            DefaultOpaqueRendererMethod::deferred()
        } else {
            DefaultOpaqueRendererMethod::forward()
        });

        let (target, checker) = {
            let mut images = world.resource_mut::<Assets<Image>>();
            let target = images.add(Image::new_target_texture(
                settings.size.x,
                settings.size.y,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
            (target, images.add(checker_image()))
        };
        let (sphere, floor, wall) = {
            let mut meshes = world.resource_mut::<Assets<Mesh>>();
            (
                meshes.add(Sphere::new(0.6).mesh().uv(64, 40)),
                meshes.add(Plane3d::default().mesh().size(12.0, 12.0)),
                meshes.add(Cuboid::new(5.0, 1.2, 0.3)),
            )
        };
        let (floor_mat, wall_mat) = {
            let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
            (
                mats.add(StandardMaterial {
                    base_color: Color::srgb(0.75, 0.75, 0.72),
                    perceptual_roughness: 0.9,
                    ..default()
                }),
                mats.add(StandardMaterial {
                    base_color: Color::srgb(0.2, 0.5, 0.3),
                    ..default()
                }),
            )
        };
        world.spawn((PreviewEntity, Mesh3d(floor), MeshMaterial3d(floor_mat)));
        world.spawn((
            PreviewEntity,
            Mesh3d(wall),
            MeshMaterial3d(wall_mat),
            Transform::from_xyz(0.0, 0.6, -1.6),
        ));
        world.spawn((
            PreviewEntity,
            DirectionalLight {
                illuminance: 6000.0,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(3.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        world.spawn((
            PreviewEntity,
            PointLight {
                intensity: 600_000.0,
                color: Color::srgb(1.0, 0.75, 0.5),
                range: 20.0,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(-2.5, 2.5, 1.5),
        ));
        let mut cam = world.spawn((
            PreviewEntity,
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            settings.tonemapping,
            DebandDither::Disabled,
            settings.msaa,
            Projection::Perspective(PerspectiveProjection {
                fov: 0.7,
                ..default()
            }),
            Transform::from_xyz(0.0, 2.6, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
        ));
        let p = settings.prepass;
        if p.depth || settings.deferred {
            cam.insert(DepthPrepass);
        }
        if p.normal {
            cam.insert(NormalPrepass);
        }
        if p.motion_vector {
            cam.insert(MotionVectorPrepass);
        }
        if p.ssao {
            cam.insert(ScreenSpaceAmbientOcclusion::default());
        }
        if settings.deferred {
            cam.insert(DeferredPrepass);
        }
        if settings.oit {
            cam.insert(OrderIndependentTransparencySettings::default());
        }
        if settings.transmission {
            cam.insert(ScreenSpaceTransmission::default());
        }
        settings.post.apply(&mut cam);

        let anchors = PreviewAnchors {
            transforms: scene.anchors(),
            sphere,
            checker,
        };
        // Everything the test's `spawn` creates also belongs to the preview.
        let before: std::collections::HashSet<Entity> =
            world.iter_entities().map(|e| e.id()).collect();
        spawn(world, &anchors);
        world.flush();
        let new = new_entities(world, &before);
        for e in new {
            world.entity_mut(e).insert(PreviewEntity);
        }
        target
    }

    pub(crate) fn teardown_preview(&mut self) {
        let world = self.world_mut();
        let ents: Vec<Entity> = world
            .query_filtered::<Entity, With<PreviewEntity>>()
            .iter(world)
            .collect();
        for e in ents {
            if let Ok(e) = world.get_entity_mut(e) {
                e.despawn();
            }
        }
        // One frame for the render world to forget the entities.
        self.update();
    }

    /// Pipelines queued in the `PipelineCache` (errors panic).
    fn waiting_pipelines(&mut self) -> usize {
        let render = self
            .app()
            .get_sub_app(RenderApp)
            .expect("GpuTestContext without a render world");
        let cache = render.world().resource::<PipelineCache>();
        let errors: Vec<String> = cache
            .pipelines()
            .filter_map(|p| match &p.state {
                CachedPipelineState::Err(e) => Some(format!("{e}")),
                _ => None,
            })
            .collect();
        assert!(
            errors.is_empty(),
            "prism_test: pipeline error in the preview:\n{}",
            errors.join("\n---\n")
        );
        cache.waiting_pipelines().count()
    }

    /// Stable capture of any camera target image (waits for the pipelines and two equal
    /// captures; panics if any pipeline is in error). For cameras built by the test itself (e.g.
    /// UI into a `RenderTarget::Image`).
    pub fn capture_target(&mut self, target: &Handle<Image>) -> Rgba8Image {
        self.capture_stable(target, 2)
    }

    /// One capture of a camera target, as it is now: no wait for the pipelines and no second
    /// capture to agree with (what [`capture_target`](Self::capture_target) does). For a scene that
    /// is not bit-deterministic (an effect: two captures of the same state differ by up to
    /// 3/255, see `Tolerance::VFX_RUN_TO_RUN`), where "two equal captures" never comes; the caller
    /// has run the frames it wants first.
    pub fn capture_target_once(&mut self, target: &Handle<Image>) -> Rgba8Image {
        self.capture(target)
    }

    fn capture(&mut self, target: &Handle<Image>) -> Rgba8Image {
        let slot: Arc<Mutex<Option<Image>>> = Arc::default();
        let sink = slot.clone();
        self.world_mut()
            .spawn(Screenshot::image(target.clone()))
            .observe(move |ev: On<ScreenshotCaptured>| {
                *sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(ev.image.clone());
            });
        self.update_until("the preview screenshot", 120, |_| {
            slot.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
        });
        let img = slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("screenshot");
        Rgba8Image::from_image(&img)
    }

    pub(crate) fn capture_stable(
        &mut self,
        target: &Handle<Image>,
        extra_frames: u32,
    ) -> Rgba8Image {
        let mut streak = 0;
        let mut frames = 0;
        while streak < READY_STREAK {
            self.update();
            frames += 1;
            assert!(
                frames < MAX_FRAMES,
                "prism_test: the preview did not stabilize (pipelines still queued after {MAX_FRAMES} frames)"
            );
            if frames >= MIN_FRAMES && self.waiting_pipelines() == 0 {
                streak += 1;
            } else {
                streak = 0;
            }
        }
        self.update_n(extra_frames);
        let mut last = self.capture(target);
        for _ in 0..MAX_CAPTURES {
            self.update_n(2);
            let next = self.capture(target);
            if next == last {
                return next;
            }
            last = next;
        }
        panic!("prism_test: the preview did not stabilize ({MAX_CAPTURES} different captures)");
    }
}

/// Entities not in `before`, excluding resource entities (in Bevy 0.20 resources are entities; a
/// resource inserted during the preview is not part of the scene).
pub(crate) fn new_entities(
    world: &World,
    before: &std::collections::HashSet<Entity>,
) -> Vec<Entity> {
    world
        .iter_entities()
        .filter(|e| !e.contains::<bevy::ecs::resource::IsResource>())
        .map(|e| e.id())
        .filter(|e| !before.contains(e))
        .collect()
}

/// The three reference `StandardMaterial`s of the [`PreviewScene::SpheresRow`],
/// [`PreviewScene::MaskedChecker`] and [`PreviewScene::OitStack`] scenes (spike C's): dielectric
/// red, metallic gold and rough blue with emissive. `alpha` multiplies the base color.
pub fn row_materials(
    alpha_mode: AlphaMode,
    alpha: f32,
    texture: Option<Handle<Image>>,
) -> [StandardMaterial; 3] {
    [
        StandardMaterial {
            base_color: Color::srgba(0.8, 0.1, 0.08, alpha),
            perceptual_roughness: 0.5,
            metallic: 0.0,
            alpha_mode,
            base_color_texture: texture.clone(),
            ..default()
        },
        StandardMaterial {
            base_color: Color::srgba(1.0, 0.78, 0.34, alpha),
            perceptual_roughness: 0.3,
            metallic: 1.0,
            alpha_mode,
            base_color_texture: texture.clone(),
            ..default()
        },
        StandardMaterial {
            base_color: Color::srgba(0.1, 0.25, 0.85, alpha),
            perceptual_roughness: 0.8,
            reflectance: 0.3,
            emissive: LinearRgba::rgb(0.0, 0.05, 0.2),
            alpha_mode,
            base_color_texture: texture,
            ..default()
        },
    ]
}

/// 8×8 white texture with checkerboard alpha (0/255), nearest.
fn checker_image() -> Image {
    let mut texels = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8u32 {
        for x in 0..8u32 {
            let a = if (x + y) & 1 == 1 { 0 } else { 255 };
            texels.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: 8,
            height: 8,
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
