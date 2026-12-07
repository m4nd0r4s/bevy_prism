//! [`ParticleEmitter`]: an emitter as an **entity component**, for particles without a VFX system
//! (`docs/vfx-particles-proposal.md` §2.10): a swarm, a field of drifting dust, an n-body
//! experiment. The entity's transform is the emitter's, its lifetime the entity's; there is no
//! `Vfx` asset, no `VfxPlayer` and no `prism_vfx`.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::{Spawn, prelude::*};
//! # #[derive(ParticleModule, Asset, TypePath, Clone)]
//! # #[particles(shader = "sim/swarm.wesl", capacity = 100_000, immortal, neighbors(radius = 1.5))]
//! # struct Swarm { #[param] cohesion: f32 }
//!
//! fn setup(mut commands: Commands, mut swarms: ResMut<Assets<Swarm>>) {
//!     commands.spawn((
//!         ParticleEmitter::new(
//!             Emitter::new(swarms.add(Swarm { cohesion: 0.6 }))
//!                 .capacity(100_000)
//!                 .spawn(Spawn::burst(100_000)),
//!         ),
//!         Transform::from_xyz(0.0, 5.0, 0.0),
//!     ));
//! }
//! ```
//!
//! The emitter starts one instance of its type (a slice of the type's arena) when it appears and
//! releases it when it goes away. [`ParticleEmitter::new`] makes a private type for the entity;
//! [`ParticleEmitter::of`] starts an instance of a named type you defined yourself, so a hundred
//! entities of one type share one set of dispatches (the batching of [`crate::arena`]).
//!
//! A module with `immortal` in `#[particles(..)]` never ages its particles: they live until the
//! entity goes away, or until something kills them (a collision with `kill`, `on_collide`).

use bevy::camera::visibility::RenderLayers;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use crate::arena::{InstanceId, InstanceInput, ParticleTypes};
use crate::emitter::{Emitter, EmitterType};
use crate::pool::ParticleSystems;

/// Where a [`ParticleEmitter`] gets its type.
#[derive(Clone, Debug, Default)]
enum Source {
    /// A private type for this entity, defined from the emitter when it starts.
    Private(Box<Emitter>),
    /// A type defined elsewhere (`ParticleTypes::define`): the entity runs an instance of it.
    Shared(EmitterType),
    /// Nothing: an emitter made from a schema (the source is not reflected). It reports an error
    /// when it starts and does nothing.
    #[default]
    None,
}

/// An emitter on an entity: simulates and draws particles with no `Vfx` and no `VfxPlayer`. See
/// the [module](self).
///
/// It follows the entity's **visibility** (`Visibility::Hidden`, or a hidden parent: the particles
/// keep simulating and are not drawn), the global [`ParticleEmitterQuality`] (a spawn multiplier a
/// settings menu moves; `prism_vfx` ties it to `VfxQuality`) and, if it has one, a distance
/// [`Lod`] ([`with_lod`](Self::with_lod)).
///
/// # Reflection
///
/// `ParticleEmitter` is `Reflect` and registered (`ReflectComponent`), so BRP and an editor can read
/// and edit the settings of a live one: `params`, `user`, `seed`, `paused`, `time_scale`,
/// `spawn_scale` and the `lod`. Its **source** (an `Emitter`, a builder with module handles and
/// closures, or a shared `EmitterType`, whose name is a `&'static str`) is not reflectable and is
/// not in the schema: an emitter made from a schema has no source and reports
/// "`ParticleEmitter` has no emitter" once, so use `ParticleEmitter::of` / `new` in code, or a
/// `VfxPlayer`, which a schema can fully describe.
#[derive(Component, Clone, Debug, Reflect)]
#[reflect(Component)]
#[require(Transform, Visibility)]
pub struct ParticleEmitter {
    #[reflect(ignore)]
    source: Source,
    params: [Vec4; 4],
    user: u32,
    seed: Option<u32>,
    paused: bool,
    time_scale: f32,
    spawn_scale: f32,
    lod: Lod,
}

/// A global multiplier on the spawners of every [`ParticleEmitter`]: a quality setting. `1.0` is
/// the emitter as authored. With `prism_vfx`, `VfxQuality::spawn_scale` sets it. A burst scaled
/// down never rounds to nothing while this is above zero.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ParticleEmitterQuality {
    /// Multiplies the rates and bursts of every emitter, live.
    pub spawn_scale: f32,
}

impl Default for ParticleEmitterQuality {
    fn default() -> Self {
        Self { spawn_scale: 1.0 }
    }
}

/// Distance and screen-size LOD of an effect or a [`ParticleEmitter`].
///
/// **Distance**, from the nearest active camera: between `reduce_from` and `cull_distance` the
/// spawners scale down linearly to `min_spawn_scale`; past `cull_distance` the effect stops
/// spawning and is not drawn (what is alive finishes unseen), and its tracks are off.
///
/// **Screen size** (optional), from the camera that sees the effect biggest: the effect is a
/// sphere of `radius` meters, and its projected size is the fraction of the viewport's height its
/// diameter covers (`radius / (distance * tan(fov / 2))` for a perspective camera,
/// `radius / half the view's height` for an orthographic one). Below `reduce_below` the spawn scale
/// falls linearly to `min_spawn_scale` at `cull_below`, and below `cull_below` the effect is off. It
/// follows the field of view, so zooming in brings a far effect back, which a distance does not.
/// Both rules can be set; the smaller scale wins and either can cull.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(Default)]
pub struct Lod {
    /// Beyond this distance (m) the effect is off.
    pub cull_distance: Option<f32>,
    /// From this distance (m) the spawn rate starts to fall.
    pub reduce_from: Option<f32>,
    /// The spawn scale at `cull_distance` and at `cull_below` (`0.25` keeps a quarter of the
    /// particles).
    pub min_spawn_scale: f32,
    /// The radius (m) of the sphere that bounds the effect, for the screen-size rule.
    pub radius: f32,
    /// Below this projected size (a fraction of the viewport's height) the effect is off.
    pub cull_below: Option<f32>,
    /// From this projected size down the spawn rate starts to fall.
    pub reduce_below: Option<f32>,
}

impl Default for Lod {
    fn default() -> Self {
        Self::NONE
    }
}

/// A camera as [`Lod`] sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodCamera {
    /// Where the camera is.
    pub position: Vec3,
    /// How its projection scales sizes.
    pub view: LodView,
}

/// How a camera's projection turns a size into a screen size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LodView {
    /// `1 / tan(fov / 2)`: a size shrinks with the distance.
    Perspective {
        /// `1 / tan(vertical fov / 2)`.
        cot_half_fov: f32,
    },
    /// A size does not depend on the distance: `size / half_height`.
    Orthographic {
        /// Half the height of the view (m).
        half_height: f32,
    },
}

impl LodCamera {
    /// The camera at `transform` with `projection` (a perspective one, by default: Bevy's
    /// `Camera3d` default is 45 degrees).
    pub fn of(transform: &GlobalTransform, projection: Option<&Projection>) -> Self {
        let view = match projection {
            Some(Projection::Orthographic(o)) => LodView::Orthographic {
                half_height: (o.area.height() * 0.5).max(f32::EPSILON),
            },
            Some(Projection::Perspective(p)) => LodView::Perspective {
                cot_half_fov: 1.0 / (p.fov * 0.5).tan().max(f32::EPSILON),
            },
            _ => LodView::Perspective {
                cot_half_fov: 1.0 / (std::f32::consts::FRAC_PI_4 * 0.5).tan(),
            },
        };
        Self {
            position: transform.translation(),
            view,
        }
    }

    /// The fraction of the viewport's height a sphere of `radius` at `at` covers.
    pub fn projected(&self, radius: f32, at: Vec3) -> f32 {
        match self.view {
            LodView::Perspective { cot_half_fov } => {
                radius * cot_half_fov / self.position.distance(at).max(f32::EPSILON)
            }
            LodView::Orthographic { half_height } => radius / half_height,
        }
    }
}

impl Lod {
    /// No LOD (the default).
    pub const NONE: Self = Self {
        cull_distance: None,
        reduce_from: None,
        min_spawn_scale: 1.0,
        radius: 1.0,
        cull_below: None,
        reduce_below: None,
    };

    /// Off beyond `cull_distance`, with the rate falling from `reduce_from` to `min_spawn_scale`.
    pub fn new(cull_distance: f32, reduce_from: f32, min_spawn_scale: f32) -> Self {
        Self {
            cull_distance: Some(cull_distance),
            reduce_from: Some(reduce_from),
            min_spawn_scale,
            ..Self::NONE
        }
    }

    /// Adds the screen-size rule to this LOD: the effect is a sphere of `radius` meters; below
    /// `reduce_below` (a fraction of the viewport's height) the rate falls, and below
    /// `cull_below` it is off.
    pub fn with_screen_size(mut self, radius: f32, cull_below: f32, reduce_below: f32) -> Self {
        self.radius = radius.max(0.0);
        self.cull_below = Some(cull_below);
        self.reduce_below = Some(reduce_below.max(cull_below));
        self
    }

    /// Is any rule set?
    pub fn is_active(&self) -> bool {
        self.cull_distance.is_some()
            || self.reduce_from.is_some()
            || self.cull_below.is_some()
            || self.reduce_below.is_some()
    }

    /// `(spawn scale, culled)` for an effect at `here`, seen by `cameras` (only the active
    /// ones): the distance rule from the nearest, the screen-size rule from the camera that sees
    /// it biggest; the smaller scale wins and either can cull.
    pub fn evaluate(&self, here: Vec3, cameras: &[LodCamera]) -> (f32, bool) {
        if cameras.is_empty() || !self.is_active() {
            return (1.0, false);
        }
        let nearest = cameras
            .iter()
            .map(|c| c.position.distance(here))
            .fold(f32::INFINITY, f32::min);
        let (mut scale, mut culled) = self.at(nearest);
        if self.cull_below.is_some() || self.reduce_below.is_some() {
            let biggest = cameras
                .iter()
                .map(|c| c.projected(self.radius, here))
                .fold(0.0f32, f32::max);
            let (s, c) = self.at_screen(biggest);
            scale = scale.min(s);
            culled |= c;
        }
        (scale, culled)
    }

    /// `(spawn scale, culled)` for an effect whose projected size is `size` (a fraction of the
    /// viewport's height).
    pub fn at_screen(&self, size: f32) -> (f32, bool) {
        if self.cull_below.is_some_and(|c| size < c) {
            return (0.0, true);
        }
        let Some(from) = self.reduce_below else {
            return (1.0, false);
        };
        if size >= from {
            return (1.0, false);
        }
        let end = self
            .cull_below
            .unwrap_or(from * 0.5)
            .min(from - f32::EPSILON);
        let f = ((from - size) / (from - end)).clamp(0.0, 1.0);
        (
            1.0 + (self.min_spawn_scale.clamp(0.0, 1.0) - 1.0) * f,
            false,
        )
    }

    /// `(spawn scale, culled)` at `distance` meters.
    pub fn at(&self, distance: f32) -> (f32, bool) {
        if self.cull_distance.is_some_and(|c| distance > c) {
            return (0.0, true);
        }
        let Some(from) = self.reduce_from else {
            return (1.0, false);
        };
        if distance <= from {
            return (1.0, false);
        }
        let end = self
            .cull_distance
            .unwrap_or(from * 2.0)
            .max(from + f32::EPSILON);
        let f = ((distance - from) / (end - from)).clamp(0.0, 1.0);
        (
            1.0 + (self.min_spawn_scale.clamp(0.0, 1.0) - 1.0) * f,
            false,
        )
    }
}

impl ParticleEmitter {
    /// An emitter with a private type: the entity's own arena, sized by the emitter's `capacity`
    /// (and `budget`, if it asks for more than one slice).
    pub fn new(emitter: Emitter) -> Self {
        Self::from_source(Source::Private(Box::new(emitter)))
    }

    /// An instance of the type `ty`, which must be defined (`ParticleTypes::define`): entities of
    /// the same type share its arena and its dispatches.
    pub fn of(ty: &EmitterType) -> Self {
        Self::from_source(Source::Shared(*ty))
    }

    fn from_source(source: Source) -> Self {
        Self {
            source,
            params: [Vec4::ZERO; 4],
            user: 0,
            seed: None,
            paused: false,
            time_scale: 1.0,
            spawn_scale: 1.0,
            lod: Lod::NONE,
        }
    }

    /// Distance LOD: the spawn rate falls between `reduce_from` and `cull_distance` (measured from
    /// the nearest active camera), and past `cull_distance` the emitter stops spawning and is not
    /// drawn (its particles live on, unseen).
    pub fn with_lod(mut self, lod: Lod) -> Self {
        self.lod = lod;
        self
    }

    /// The four per-instance `vec4` parameters (`in.instance.params` in WESL).
    pub fn with_params(mut self, params: [Vec4; 4]) -> Self {
        self.params = params;
        self
    }

    /// The instance's `user` value (`in.instance.user`, and the `user` of its typed events).
    pub fn with_user(mut self, user: u32) -> Self {
        self.user = user;
        self
    }

    /// The instance's seed (the default is derived from the entity).
    pub fn with_seed(mut self, seed: u32) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Scales the spawners (rates and bursts) of this instance.
    pub fn with_spawn_scale(mut self, scale: f32) -> Self {
        self.spawn_scale = scale.max(0.0);
        self
    }

    /// Pauses or resumes the simulation (the particles stay where they are, still drawn).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Time scale of the instance's clock and step (`1.0` by default).
    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = scale.max(0.0);
    }

    /// Writes one of the four per-instance `vec4` parameters.
    pub fn set_param(&mut self, slot: usize, value: Vec4) {
        self.params[slot] = value;
    }
}

/// What a running [`ParticleEmitter`] is: its type and its instance. Added by the plugin when the
/// emitter starts; read it to ask the arena about the emitter (`ParticleTypes::counters(&state.ty)`
/// for an emitter with `with_stats()`, `ParticleTypes::report(state.instance)`).
#[derive(Component, Clone, Copy, Debug)]
pub struct ParticleEmitterState {
    /// The type the entity's instance belongs to.
    pub ty: EmitterType,
    /// The instance (a slice of the type's arena).
    pub instance: InstanceId,
    /// The type is private to the entity (it is removed with it).
    pub private: bool,
    /// The instance's clock (s).
    pub clock: f32,
}

#[derive(Resource, Default)]
struct Failed(HashMap<Entity, ()>);

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Failed>()
        .init_resource::<ParticleEmitterQuality>()
        .add_observer(release)
        .configure_sets(
            PreUpdate,
            EmitterSystems
                .after(ParticleSystems::Tick)
                .before(ParticleSystems::Init),
        )
        .add_systems(PreUpdate, (stop, drive).chain().in_set(EmitterSystems));
}

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
struct EmitterSystems;

/// A root entity's `Transform` is current (the propagation runs at the end of the frame); a
/// child's `GlobalTransform` is the best there is.
fn world_matrix(g: &GlobalTransform, t: &Transform, child: bool) -> Mat4 {
    if child { g.to_matrix() } else { t.to_matrix() }
}

type EmitterQuery = (
    Entity,
    &'static ParticleEmitter,
    Option<&'static mut ParticleEmitterState>,
    &'static GlobalTransform,
    &'static Transform,
    Has<ChildOf>,
    Option<&'static InheritedVisibility>,
    Option<&'static RenderLayers>,
);

/// Starts new emitters and feeds the running ones their clock, step and transform.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    time: Res<Time>,
    mut types: ResMut<ParticleTypes>,
    mut failed: ResMut<Failed>,
    quality: Res<ParticleEmitterQuality>,
    cameras: Query<(&GlobalTransform, &Camera, Option<&Projection>)>,
    mut q: Query<EmitterQuery>,
) {
    let dt_frame = time.delta_secs().min(1.0 / 30.0);
    let lod_cameras: Vec<LodCamera> = cameras
        .iter()
        .filter(|(_, c, _)| c.is_active)
        .map(|(g, _, p)| LodCamera::of(g, p))
        .collect();
    for (entity, e, state, g, local, child, visibility, layers) in &mut q {
        let matrix = world_matrix(g, local, child);
        // Quality and distance scale the spawners; hidden or far away is not drawn.
        let mut spawn_scale = e.spawn_scale * quality.spawn_scale;
        let mut visible = visibility.is_none_or(|v| v.get());
        if e.lod.is_active() {
            let (scale, culled) = e.lod.evaluate(matrix.w_axis.truncate(), &lod_cameras);
            spawn_scale *= scale;
            visible &= !culled;
        }
        let seed = e
            .seed
            .unwrap_or_else(|| (entity.to_bits() as u32).wrapping_mul(0x9e37_79b9));
        let input = |clock: f32| InstanceInput {
            world_from_local: matrix,
            time: clock,
            dt: dt_frame * e.time_scale,
            paused: e.paused,
            spawning: true,
            visible,
            params: e.params,
            user: e.user,
            seed,
            extra_spawns: 0,
            spawn_scale,
            layers: layers.cloned().unwrap_or_default(),
        };
        match state {
            Some(mut s) => {
                if !e.paused {
                    s.clock += dt_frame * e.time_scale;
                }
                types.set_input(s.instance, input(s.clock));
            }
            None => {
                if failed.0.contains_key(&entity) {
                    continue;
                }
                let (ty, private) = match &e.source {
                    Source::Private(em) => {
                        let ty = EmitterType::derived(entity.to_bits(), "particle_emitter");
                        if let Err(err) = types.define(&ty, (**em).clone()) {
                            error!("ParticleEmitter on {entity:?}: {err}");
                            failed.0.insert(entity, ());
                            continue;
                        }
                        (ty, true)
                    }
                    Source::Shared(ty) => {
                        if !types.is_defined(ty) {
                            error!(
                                "ParticleEmitter on {entity:?}: the type `{}` is not defined",
                                ty.name()
                            );
                            failed.0.insert(entity, ());
                            continue;
                        }
                        (*ty, false)
                    }
                    Source::None => {
                        error!(
                            "ParticleEmitter on {entity:?} has no emitter (one made from a schema \
                             has none): make it with `ParticleEmitter::new` or `::of`"
                        );
                        failed.0.insert(entity, ());
                        continue;
                    }
                };
                match types.start(&ty, input(0.0)) {
                    Ok(instance) => {
                        commands.entity(entity).insert(ParticleEmitterState {
                            ty,
                            instance,
                            private,
                            clock: 0.0,
                        });
                    }
                    Err(err) => {
                        error!("ParticleEmitter on {entity:?}: {err:?}");
                        failed.0.insert(entity, ());
                        if private {
                            types.remove(&ty, &mut commands);
                        }
                    }
                }
            }
        }
    }
}

/// An entity that lost its `ParticleEmitter` loses its state, which releases the instance.
fn stop(
    mut commands: Commands,
    q: Query<Entity, (With<ParticleEmitterState>, Without<ParticleEmitter>)>,
    mut failed: ResMut<Failed>,
    mut removed: RemovedComponents<ParticleEmitter>,
) {
    for e in q.iter() {
        commands.entity(e).remove::<ParticleEmitterState>();
    }
    for e in removed.read() {
        failed.0.remove(&e);
    }
}

/// Releases the instance of a state that goes away (the entity despawned, or the emitter removed),
/// and the private type with it.
fn release(
    trigger: On<Remove<ParticleEmitterState>>,
    mut commands: Commands,
    mut types: ResMut<ParticleTypes>,
    states: Query<&ParticleEmitterState>,
) {
    let Ok(s) = states.get(trigger.entity) else {
        return;
    };
    types.release(s.instance);
    if s.private {
        types.remove(&s.ty, &mut commands);
    }
}
