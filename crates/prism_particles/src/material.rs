//! [`StdParticleMaterial`]: the ready-made material for billboard particles.
//!
//! It is an ordinary `SurfaceMaterial` that Prism ships (a particle renderer is **not** a new
//! contract, decision D8): the same `vertex()` hook and `surface()` as a material you write, so
//! variants, textures, blend modes and hot reload work as in the [surface material
//! guide](../../../docs/guide/materials.md). It covers most effects with no WESL at all:
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::prelude::*;
//! use prism_material::Blend;
//!
//! fn setup(mut materials: ResMut<Assets<StdParticleMaterial>>, assets: Res<AssetServer>) {
//!     let smoke = materials.add(
//!         StdParticleMaterial::default()
//!             .with_texture(assets.load("vfx/smoke_8x8.png"))
//!             .with_flipbook(Flipbook { columns: 8, rows: 8, fps: 24.0, blend_frames: true })
//!             .with_blend(Blend::AlphaBlend)
//!             .with_soft_fade(0.3)
//!             .with_emissive_scale(1.0),
//!     );
//!     // ParticleRender::billboard(smoke)
//! }
//! ```
//!
//! - **Texture**: multiplies the particle's color; without one, a soft disc.
//! - **Flipbook**: `columns × rows` frames in the texture, played at `fps` frames per second of
//!   the particle's age (looping), or once over its life with `fps = 0`; `blend_frames` cross-fades
//!   neighbouring frames.
//! - **Blend**: `AlphaBlend` (sort the emitter back to front), `Additive`, `Premultiplied` or
//!   `Multiply`.
//! - **Soft fade**: the quad fades out over `soft_fade` meters where it meets opaque geometry
//!   (needs the camera's `DepthPrepass` and `Msaa::Off`, like depth collision; without them it
//!   does nothing).
//! - **Emissive scale** multiplies the color, so HDR particles can drive bloom.
//! - **Lighting** is unlit: it stays cheap. Lit particles (an ambient term plus one directional
//!   light, and `light@1` as an opt-in) arrive with the renderers of the next session.

use bevy::color::LinearRgba;
use bevy::math::Vec4;
use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::InstanceTransform;
use prism_material::prelude::*;

use crate::render::ParticleMaterial;

/// A flipbook: an animation laid out as a grid of frames in the texture, row by row from the
/// top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flipbook {
    /// Frames per row.
    pub columns: u32,
    /// Rows.
    pub rows: u32,
    /// Frames per second of the particle's age (looping). `0.0`: plays once over the particle's
    /// life.
    pub fps: f32,
    /// Cross-fade neighbouring frames (smoother at low `fps`; costs a second texture sample).
    pub blend_frames: bool,
}

/// The material of billboard particles: texture, flipbook, blend modes and a soft depth fade. See
/// the [module docs](self).
///
/// The fields are the GPU-shaped state; build it with the `with_*` methods.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "embedded://prism_particles/std_particle.wesl",
    name = "std_particle_material",
    model = Unlit,
    blend = AlphaBlend,
    prepass = false,
    shadows = false,
    depth_write = false
)]
pub struct StdParticleMaterial {
    /// Multiplies the particle's color.
    #[param]
    pub tint: LinearRgba,
    /// Multiplies the color's `rgb` (HDR for bloom).
    #[param]
    pub emissive_scale: f32,
    /// Soft fade distance in meters; `0` = off.
    #[param]
    pub soft_fade: f32,
    /// `(columns, rows, fps, 0)`.
    #[param]
    pub flipbook_grid: Vec4,
    /// The texture (a soft disc without one).
    #[texture]
    pub texture: Option<Handle<Image>>,
    /// Is there a flipbook?
    #[variant]
    pub flipbook: bool,
    /// Cross-fade flipbook frames?
    #[variant]
    pub blend_frames: bool,
    /// Blend mode.
    #[blend]
    pub blend: Blend,
    /// The pool's instances (bound by the pool).
    #[storage(read)]
    pub instances: GpuBuffer<InstanceTransform>,
    /// The pool's extras (bound by the pool).
    #[storage(read)]
    pub extras: GpuBuffer<Vec4>,
}

impl Default for StdParticleMaterial {
    fn default() -> Self {
        Self {
            tint: LinearRgba::WHITE,
            emissive_scale: 1.0,
            soft_fade: 0.0,
            flipbook_grid: Vec4::ZERO,
            texture: None,
            flipbook: false,
            blend_frames: false,
            blend: Blend::AlphaBlend,
            // Placeholders: the pool binds its own buffers when it is created.
            instances: GpuBuffer::from_handle(Handle::default()),
            extras: GpuBuffer::from_handle(Handle::default()),
        }
    }
}

impl StdParticleMaterial {
    /// The texture (multiplies the particle's color).
    pub fn with_texture(mut self, texture: Handle<Image>) -> Self {
        self.texture = Some(texture);
        self
    }

    /// Plays the texture as a flipbook.
    pub fn with_flipbook(mut self, flipbook: Flipbook) -> Self {
        self.flipbook = true;
        self.blend_frames = flipbook.blend_frames;
        self.flipbook_grid = Vec4::new(
            flipbook.columns.max(1) as f32,
            flipbook.rows.max(1) as f32,
            flipbook.fps,
            0.0,
        );
        self
    }

    /// The blend mode: `AlphaBlend`, `Additive`, `Premultiplied` or `Multiply`.
    pub fn with_blend(mut self, blend: Blend) -> Self {
        self.blend = blend;
        self
    }

    /// Fade over `meters` where the quad meets opaque geometry (`0`: off).
    pub fn with_soft_fade(mut self, meters: f32) -> Self {
        self.soft_fade = meters.max(0.0);
        self
    }

    /// Multiplies the color (HDR values drive bloom).
    pub fn with_emissive_scale(mut self, scale: f32) -> Self {
        self.emissive_scale = scale;
        self
    }

    /// Tints the particle's color.
    pub fn with_tint(mut self, tint: LinearRgba) -> Self {
        self.tint = tint;
        self
    }
}

impl ParticleMaterial for StdParticleMaterial {
    const EXTRAS: bool = true;

    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }

    fn set_extras(&mut self, extras: GpuBuffer<Vec4>) {
        self.extras = extras;
    }
}
