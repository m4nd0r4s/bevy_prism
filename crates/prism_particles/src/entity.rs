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

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use crate::arena::{InstanceId, InstanceInput, ParticleTypes};
use crate::emitter::{Emitter, EmitterType};
use crate::pool::ParticleSystems;

/// Where a [`ParticleEmitter`] gets its type.
#[derive(Clone, Debug)]
enum Source {
    /// A private type for this entity, defined from the emitter when it starts.
    Private(Box<Emitter>),
    /// A type defined elsewhere (`ParticleTypes::define`): the entity runs an instance of it.
    Shared(EmitterType),
}

/// An emitter on an entity: simulates and draws particles with no `Vfx` and no `VfxPlayer`. See
/// the [module](self).
#[derive(Component, Clone, Debug)]
pub struct ParticleEmitter {
    source: Source,
    params: [Vec4; 4],
    user: u32,
    seed: Option<u32>,
    paused: bool,
    time_scale: f32,
    spawn_scale: f32,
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
        }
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
);

/// Starts new emitters and feeds the running ones their clock, step and transform.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    time: Res<Time>,
    mut types: ResMut<ParticleTypes>,
    mut failed: ResMut<Failed>,
    mut q: Query<EmitterQuery>,
) {
    let dt_frame = time.delta_secs().min(1.0 / 30.0);
    for (entity, e, state, g, local, child) in &mut q {
        let matrix = world_matrix(g, local, child);
        let seed = e
            .seed
            .unwrap_or_else(|| (entity.to_bits() as u32).wrapping_mul(0x9e37_79b9));
        let input = |clock: f32| InstanceInput {
            world_from_local: matrix,
            time: clock,
            dt: dt_frame * e.time_scale,
            paused: e.paused,
            spawning: true,
            visible: true,
            params: e.params,
            user: e.user,
            seed,
            extra_spawns: 0,
            spawn_scale: e.spawn_scale,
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
