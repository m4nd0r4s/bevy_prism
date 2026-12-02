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
//! - **Lighting** is unlit by default. [`ParticleLighting::Lit`] adds the cheap lighting: a
//!   per-emitter ambient plus a directional term per directional light (the view's first four:
//!   the brightest at unit brightness, the others in proportion, each with its direction and
//!   tint), with the quad's own normal or a spherical one. No point lights and no shadows.
//!   `light@1` (the full light loop, `light()`, Toon) is opt-in on a material of your own with
//!   `model = ...`: see the guide.
//! - **Renderers**: the same material serves [`ParticleRender::billboard`](crate::ParticleRender::billboard), `stretched`,
//!   `oriented`, `mesh` and `ribbon` (the renderer picks the variant through
//!   [`ParticleMaterial::set_render`]); `stretched` takes its settings from the renderer, a ribbon's
//!   width scale and UV scale from [`StdParticleMaterial::with_ribbon`].
//! - **Frame role**: a layout with a `#[particle(frame)]` field drives the flipbook per particle.

use bevy::color::LinearRgba;
use bevy::math::Vec4;
use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::InstanceTransform;
use prism_material::prelude::*;

use crate::render::{ParticleMaterial, ParticleShape, RenderInfo};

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

/// How the particles of a [`StdParticleMaterial`] are lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleLighting {
    /// The color as it is (the default): fire, sparks, glows.
    Unlit,
    /// The cheap lighting: `color * (ambient + light * wrapped N.L)`, summed over the view's
    /// directional lights (up to four; the brightest at unit brightness, the others in
    /// proportion, each with its direction and tint, times `light`).
    Lit {
        /// The emitter's ambient light (linear RGB), what the particle shows facing away from the
        /// light.
        ambient: LinearRgba,
        /// Scales the directional term.
        light: f32,
        /// Wraps the light around the particle: `0` is Lambert, `1` lights the whole sphere
        /// (soft smoke).
        wrap: f32,
        /// The normal `N`.
        normal: ParticleNormal,
    },
}

impl ParticleLighting {
    /// A sensible lit mode: a quarter of white ambient, the light at full strength, a little wrap,
    /// spherical normals.
    pub fn lit() -> Self {
        Self::Lit {
            ambient: LinearRgba::gray(0.25),
            light: 1.0,
            wrap: 0.25,
            normal: ParticleNormal::Spherical,
        }
    }
}

/// The normal of a lit particle quad ([`ParticleLighting::Lit`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleNormal {
    /// The quad's own normal (toward the camera for a billboard): one shade per particle.
    Quad,
    /// A sphere's: the quad's UV as a point on a hemisphere facing out of the quad, so a puff is
    /// lit like a ball (an impostor normal).
    Spherical,
}

/// The material of particles: texture, flipbook, blend modes, a soft depth fade, cheap lighting,
/// and all the renderers (billboard, stretched, oriented, mesh, ribbon). See the [module docs](self).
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
    depth_write = false,
    cull = None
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
    /// `(velocity_scale, min_length, max_length, 0)` (stretched particles).
    #[param]
    pub stretch: Vec4,
    /// `(width scale, uv scale, 0, 0)` (ribbons).
    #[param]
    pub ribbon: Vec4,
    /// The emitter's ambient light (`rgb`, lit particles).
    #[param]
    pub ambient: Vec4,
    /// `(light scale, wrap, spherical normal 0..1, 0)` (lit particles).
    #[param]
    pub lighting: Vec4,
    /// The texture (a soft disc without one).
    #[texture]
    pub texture: Option<Handle<Image>>,
    /// Is there a flipbook?
    #[variant]
    pub flipbook: bool,
    /// Cross-fade flipbook frames?
    #[variant]
    pub blend_frames: bool,
    /// Cheap lighting?
    #[variant]
    pub lit: bool,
    /// The renderer's shape (set by the renderer: see [`ParticleMaterial::set_render`]).
    #[variant]
    pub stretched: bool,
    /// See `stretched`.
    #[variant]
    pub oriented: bool,
    /// See `stretched`.
    #[variant]
    pub mesh_shape: bool,
    /// See `stretched`.
    #[variant]
    pub ribbon_shape: bool,
    /// The mesh is several meshes merged: the particle's `mesh_index` picks one.
    #[variant]
    pub mesh_groups: bool,
    /// The ribbon's strips lie in the plane of the points' `axis`.
    #[variant]
    pub ribbon_flat: bool,
    /// The pool writes the attributes (velocity, frame, axis): the extras are three `vec4`s.
    #[variant]
    pub attrs: bool,
    /// The flipbook frame comes from the layout's `frame` role.
    #[variant]
    pub frame_role: bool,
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
            stretch: Vec4::new(0.04, 0.0, 4.0, 0.0),
            ribbon: Vec4::new(1.0, 1.0, 0.0, 0.0),
            ambient: Vec4::new(0.25, 0.25, 0.25, 1.0),
            lighting: Vec4::new(1.0, 0.25, 1.0, 0.0),
            texture: None,
            flipbook: false,
            blend_frames: false,
            lit: false,
            stretched: false,
            oriented: false,
            mesh_shape: false,
            ribbon_shape: false,
            mesh_groups: false,
            ribbon_flat: false,
            attrs: false,
            frame_role: false,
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

    /// How the particles are lit (unlit by default).
    pub fn with_lighting(mut self, lighting: ParticleLighting) -> Self {
        match lighting {
            ParticleLighting::Unlit => self.lit = false,
            ParticleLighting::Lit {
                ambient,
                light,
                wrap,
                normal,
            } => {
                self.lit = true;
                self.ambient = Vec4::new(ambient.red, ambient.green, ambient.blue, 1.0);
                self.lighting = Vec4::new(
                    light,
                    wrap.max(0.0),
                    match normal {
                        ParticleNormal::Quad => 0.0,
                        ParticleNormal::Spherical => 1.0,
                    },
                    0.0,
                );
            }
        }
        self
    }

    /// Ribbons: scales every point's width (the point's `size`) and the UV along the length (the
    /// UV runs from 0 at a ribbon's newest point to 1 at the end of its life; a scale above 1
    /// repeats the texture).
    pub fn with_ribbon(mut self, width_scale: f32, uv_scale: f32) -> Self {
        self.ribbon = Vec4::new(width_scale, uv_scale, 0.0, 0.0);
        self
    }
}

impl ParticleMaterial for StdParticleMaterial {
    const EXTRAS: bool = true;
    const ATTRS: bool = true;

    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }

    fn set_extras(&mut self, extras: GpuBuffer<Vec4>) {
        self.extras = extras;
    }

    fn set_render(&mut self, info: &RenderInfo) {
        self.stretched = info.shape == ParticleShape::Stretched;
        self.oriented = info.shape == ParticleShape::Oriented;
        self.mesh_shape = info.shape == ParticleShape::Mesh;
        self.ribbon_shape = info.shape == ParticleShape::Ribbon;
        self.mesh_groups = info.mesh_groups;
        self.ribbon_flat = info.ribbon_flat;
        self.attrs = info.attrs;
        self.frame_role = info.attrs && info.frame_role;
        self.stretch = Vec4::new(
            info.stretch.velocity_scale,
            info.stretch.min_length,
            info.stretch.max_length,
            0.0,
        );
    }
}
