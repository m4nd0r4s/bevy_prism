//! [`ParticleModule`]: the logic of a particle simulation (`spawn()` and `update()` in WESL), its
//! `#[param]` parameters, curves and gradients, and its [`ParticleLayout`].

use bevy::prelude::*;
use prism_gpu::GpuType;

use crate::fields::{FieldInfo, FieldValue};
use crate::layout::ParticleLayout;
use prism_material::fields::{Changed, MatSetError};

/// Collision of a module (`#[particles(collide = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleCollide {
    /// No collision.
    #[default]
    None,
    /// Against the prepass depth (and normals) of each camera (`DepthPrepass` + `NormalPrepass`,
    /// `Msaa::Off`). The layout needs a `velocity`.
    Depth,
}

/// The neighbours grid of a module (`#[particles(neighbors(radius = 1.5))]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NeighborsInfo {
    /// Cell size (m): the radius `neighbors()` is built for. A query radius up to twice the cell
    /// size is supported.
    pub radius: f32,
    /// Cells per axis (a power of two: 16, 32, 64 or 128); the grid wraps around, so it has no
    /// bounds.
    pub dim: u32,
    /// Which axes select a cell: all three, or a plane (a 2D flock: the walk is 3 x 3 cells, not
    /// 3 x 3 x 3, and the grid is `dim²` cells).
    pub plane: NeighborPlane,
}

/// The axes of a [`NeighborsInfo`] grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NeighborPlane {
    /// A 3D grid.
    #[default]
    Volume,
    /// X and Y select the cell; Z does not (a 2D game on the XY plane).
    XY,
    /// X and Z select the cell (a flock on the ground).
    XZ,
    /// Y and Z select the cell.
    YZ,
}

impl NeighborPlane {
    /// The value the kernels read (`0` for a volume, `1` XY, `2` XZ, `3` YZ).
    pub const fn code(self) -> u32 {
        match self {
            Self::Volume => 0,
            Self::XY => 1,
            Self::XZ => 2,
            Self::YZ => 3,
        }
    }

    /// Cells of a grid `dim` cells wide.
    pub const fn cells(self, dim: u32) -> u32 {
        match self {
            Self::Volume => dim * dim * dim,
            _ => dim * dim,
        }
    }
}

/// Configuration of a module type (from `#[particles(..)]`).
#[derive(Clone, Copy, Debug)]
pub struct ParticleInfo {
    /// Asset path of the module's WESL file.
    pub shader: &'static str,
    /// Maximum particles (alive at the same time).
    pub capacity: u32,
    /// Collision with the scene depth (`collide = Depth`).
    pub collide: ParticleCollide,
    /// Does Prism move `pos += vel * dt` after `update()`? (`integrate = false`: the module does
    /// its own integration; ageing and death stay automatic.)
    pub integrate: bool,
    /// Collision with the analytic colliders (`collide = Colliders`): the module gets a world pass.
    pub colliders: bool,
    /// The module reads the world force fields (`fields`): `wind(pos, vel, time)` is generated.
    pub fields: bool,
    /// The module has an `on_collide` hook (needs `collide = Colliders`).
    pub on_collide: bool,
    /// The module has an `on_death` hook.
    pub on_death: bool,
    /// Particles do not age and never die of old age (`immortal`): a swarm.
    pub immortal: bool,
    /// The module emits typed events to the CPU (`events(T, capacity = N)`).
    pub has_event: bool,
    /// Typed events the ring holds before the oldest are overwritten.
    pub event_capacity: u32,
    /// The neighbours grid, if the module has one.
    pub neighbors: Option<NeighborsInfo>,
}

impl ParticleInfo {
    /// Does the module need the world pass (a kernel after `update()` that solves the colliders and
    /// calls the hooks)?
    pub fn needs_world_pass(&self) -> bool {
        self.colliders || self.on_collide || self.on_death || self.has_event
    }
}

/// A `#[texture]` field of a module: a texture (and optionally a sampler) the simulation reads, as
/// `prism_generated::<name>::<field>` (and `<field>_sampler`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureBinding {
    /// The field's name: the texture's name in the generated WESL.
    pub name: &'static str,
    /// `<name>_sampler`.
    pub sampler_name: &'static str,
    /// `dim = "3d"` (`texture_3d<f32>`), otherwise `texture_2d<f32>`.
    pub d3: bool,
    /// `#[texture(sampler)]`: a filtering sampler is bound after the texture.
    pub sampler: bool,
}

/// The event type of a module that has no `events(..)`.
#[prism_gpu::gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoEvent {
    /// Unused.
    pub unused: u32,
}

/// The value type of a `#[curve]` field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LutValue {
    /// `ParticleCurve<f32>`: four samples per `vec4`.
    F32,
    /// `ParticleCurve<Vec2>`: two samples per `vec4`.
    Vec2,
    /// `ParticleCurve<Vec3>`: one sample per `vec4`.
    Vec3,
}

/// What kind of lookup table a `#[curve]` or `#[gradient]` field is, and how many samples it has
/// (`#[curve(samples = N)]`, 64 by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LutKind {
    /// `ParticleCurve<f32| Vec2 | Vec3>`: `fn <field>(t: f32) -> f32 | vec2<f32> | vec3<f32>`.
    Curve {
        /// Samples in the table.
        samples: u32,
        /// What each sample is.
        value: LutValue,
    },
    /// `ParticleGradient`: `fn <field>(t: f32) -> vec4<f32>`.
    Gradient {
        /// Samples in the table.
        samples: u32,
    },
}

/// A particle simulation type: the WESL module with `spawn()`/`update()`, the `#[param]`
/// parameters (`prism_generated::<name>::params`), the curves and gradients, and the layout of
/// the particles it simulates. Implemented by `#[derive(ParticleModule)]`.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_particles::prelude::*;
///
/// #[derive(ParticleModule, Asset, TypePath, Clone)]
/// #[particles(shader = "vfx/embers.wesl", capacity = 20_000, collide = Depth)]
/// struct Embers {
///     #[param] lift: f32,
///     #[curve] size_over_life: ParticleCurve<f32>,
///     #[gradient] color_over_life: ParticleGradient,
/// }
///
/// App::new()
///     .add_plugins((DefaultPlugins, PrismParticlesPlugin))
///     .add_particle_module::<Embers>();
/// ```
///
/// ```wesl
/// // assets/vfx/embers.wesl
/// import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, life01};   // StdParticle layout
/// import bevy_prism::particles::{random::random, shape::cone, forces::curl_noise};
/// import prism_generated::embers::{params, size_over_life, color_over_life};
///
/// fn spawn(in: SpawnInput) -> Particle {
///     var p = in.particle;
///     let s = cone(in.seed, 25.0, 0.2);
///     p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
///     p.vel = s.direction * (1.0 + random(in.seed ^ 3u));
///     p.life = 1.5 + random(in.seed ^ 7u);
///     return p;
/// }
///
/// fn update(in: UpdateInput, p: Particle) -> Particle {
///     var q = p;
///     q.vel.y += params.lift * in.dt;
///     q.vel += curl_noise(q.pos * 0.5, in.time) * 0.3 * in.dt;
///     q.size = size_over_life(life01(q));
///     q.color = color_over_life(life01(q));
///     return q;
/// }
/// ```
pub trait ParticleModule: Asset + Clone {
    /// The attributes of the particles.
    type Layout: ParticleLayout;
    /// The `#[param]` parameters, curves and gradients as a uniform.
    type Params: GpuType + Copy + Send + Sync + 'static;
    /// The typed event the module's hooks emit to the CPU (`events(T)`); [`NoEvent`] without one.
    type Event: GpuType + Copy + Send + Sync + 'static;
    /// Name in snake_case (`embers`).
    const NAME: &'static str;
    /// Generated bindings module (`prism_generated::embers`).
    const MODULE: &'static str;
    /// Name of the world pass kernel (`embers_world`), a module with hooks, colliders or events.
    const WORLD_NAME: &'static str;
    /// Generated bindings module of the world pass (`prism_generated::embers_world`): the module's
    /// hooks import `emit_event` from it.
    const WORLD_MODULE: &'static str;
    /// Name of the event type (`RaindropHit`), for `Emitter::events([..])` and `.vfx.ron`.
    const EVENT_NAME: &'static str;
    /// Configuration of the type.
    fn info() -> ParticleInfo;
    /// The current parameters (curves and gradients are baked here).
    fn params(&self) -> Self::Params;
    /// The `#[curve]` and `#[gradient]` fields, in declaration order.
    fn luts() -> Vec<(&'static str, LutKind)> {
        Vec::new()
    }
    /// The meshes whose surfaces the module samples (`#[mesh_sampler]`), in field order.
    fn mesh_sampler_handles(&self) -> Vec<Handle<Mesh>> {
        Vec::new()
    }
    /// The `#[texture]` fields (at most four), in field order: bound in the simulation kernel and
    /// in the world pass, read from `spawn()`/`update()` and the hooks (`textureLoad`,
    /// `textureSampleLevel`).
    fn textures() -> Vec<TextureBinding> {
        Vec::new()
    }
    /// The images of the `#[texture]` fields, in the same order as [`textures`](Self::textures).
    /// While one is not loaded the type's dispatches wait for it.
    fn texture_handles(&self) -> Vec<Handle<Image>> {
        Vec::new()
    }
    /// The `#[param]` fields a Vfx can bind **per instance**: `f32`, `Vec2`, `Vec3`, `Vec4` and
    /// `LinearRgba` fields (their component count), the first eight in declaration order. Each gets
    /// a generated `<field>_for(instance)` function in the module's WESL.
    fn bindable_params() -> Vec<(&'static str, u32)> {
        Vec::new()
    }
    /// The names of the `#[mesh_sampler]` fields (generated as `fn <name>(seed) -> ShapeSample` in
    /// the module's WESL).
    fn mesh_samplers() -> Vec<&'static str> {
        Vec::new()
    }
    /// The schema of the editable fields (`#[param]`, `#[curve]`, `#[gradient]`), in declaration
    /// order. Generated by the derive; see [`fields`](crate::fields).
    fn fields() -> Vec<FieldInfo> {
        Vec::new()
    }
    /// The value of the field `name`, if it is in the schema.
    fn get_field(&self, name: &str) -> Option<FieldValue> {
        let _ = name;
        None
    }
    /// Writes the field `name` ([`Changed::No`] if it already has that value).
    fn set_field(&mut self, name: &str, value: &FieldValue) -> Result<Changed, MatSetError> {
        let _ = value;
        Err(MatSetError::Unknown {
            name: name.to_string(),
            known: Vec::new(),
        })
    }
}
