//! The [`ParticleEffect`] component: a **thin deprecated wrapper** over a one-instance emitter
//! type. Every `ParticleEffect` defines a private [`EmitterType`] (budget = the module's
//! `capacity`, one slice) and one instance in it; the spawn accumulator, the sub-emitter links
//! and the counters read back to the CPU live here. New code uses [`Emitter`] and
//! [`VfxPlayer`](crate::VfxPlayer).
#![allow(deprecated)]

use std::collections::VecDeque;

use bevy::camera::visibility::RenderLayers;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_particles::{
    Emitter, EmitterType, InstanceId, InstanceInput, ParticleCollision, ParticleModule,
    ParticleRender, ParticleSort, ParticleSystems, ParticleTypes,
};

/// A particle emitter of a module type (`ParticleModule`). The entity's `Transform` is the
/// emitter's (`SpawnInput.origin`/`world_from_local`); particles live in world space.
///
/// **Deprecated**: this is a thin wrapper over the emitter model of V2, kept for one release. It
/// is one private [`Emitter`] type with one instance. Prefer [`Emitter`] (`Spawn::rate`,
/// `Spawn::bursts`, `Spawn::per_meter`, `Spawn::on_death_of`) in an
/// [`EmitterSet`](crate::EmitterSet), played by a [`VfxPlayer`](crate::VfxPlayer): instances of
/// one type share their buffers and dispatches, a `ParticleEffect` does not.
#[derive(Component, Clone, Debug)]
#[require(Transform)]
#[deprecated(
    note = "use `Emitter` and `VfxPlayer` (instances of one type share an arena and their \
            dispatches); `ParticleEffect` stays as a thin wrapper for one release"
)]
pub struct ParticleEffect {
    emitter: Emitter,
    /// Spawns per second.
    pub spawn_rate: f32,
    /// Spawns at once, on the first frame (reset to zero afterwards).
    pub burst: u32,
    /// Sub-emitter: `(parent, n)` = `n` children per death of a parent particle.
    pub parent: Option<(Entity, u32)>,
    /// Drawing (without it, simulation only).
    pub render: Option<ParticleRender>,
    /// Draw order.
    pub sort: ParticleSort,
    /// Collision response (only with `collide = Depth`).
    pub collision: ParticleCollision,
    /// Reads counters back to the CPU every frame ([`ParticleEffectStats`]).
    pub stats: bool,
    /// Particle seed.
    pub seed: u32,
}

impl ParticleEffect {
    /// An emitter of the module `module` (the type registered with `add_vfx_module::<M>()` or
    /// `add_particle_module::<M>()`).
    pub fn new<M: ParticleModule>(module: Handle<M>) -> Self {
        Self {
            emitter: Emitter::new(module),
            spawn_rate: 0.0,
            burst: 0,
            parent: None,
            render: None,
            sort: ParticleSort::None,
            collision: ParticleCollision::default(),
            stats: false,
            seed: 0x5eed_u32,
        }
    }

    /// Spawns per second.
    pub fn spawn_rate(mut self, per_second: f32) -> Self {
        self.spawn_rate = per_second;
        self
    }

    /// `n` spawns at once.
    pub fn burst(mut self, n: u32) -> Self {
        self.burst = n;
        self
    }

    /// Sub-emitter: `n` particles spawn where each particle of `parent` dies, in the same frame
    /// (`SpawnInput.from_event`, `SpawnInput.parent`).
    pub fn on_death_of(mut self, parent: Entity, n: u32) -> Self {
        self.parent = Some((parent, n));
        self
    }

    /// Drawing.
    pub fn render(mut self, render: ParticleRender) -> Self {
        self.render = Some(render);
        self
    }

    /// Draw order.
    pub fn sort(mut self, sort: ParticleSort) -> Self {
        self.sort = sort;
        self
    }

    /// Collision response.
    pub fn collision(mut self, collision: ParticleCollision) -> Self {
        self.collision = collision;
        self
    }

    /// Reads the counters (alive, inversions, tunneled) back to the CPU every frame.
    pub fn with_stats(mut self) -> Self {
        self.stats = true;
        self
    }

    /// Seed.
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// The module asset.
    pub fn module(&self) -> &bevy::asset::UntypedHandle {
        self.emitter.module()
    }

    /// The emitter this effect is a wrapper of, with the effect's current settings applied.
    fn definition(&self) -> Emitter {
        let mut e = self
            .emitter
            .clone()
            .sort(self.sort)
            .collision(self.collision);
        e = e.seed(self.seed);
        if let Some(r) = &self.render {
            e = e.render(r.clone());
        }
        if self.stats {
            e = e.with_stats();
        }
        e
    }
}

/// An effect's counters read from the GPU ([`ParticleEffect::with_stats`]), all from the same
/// frame.
#[derive(Component, Clone, Copy, Debug, Default, Reflect)]
#[reflect(Component, Default)]
pub struct ParticleEffectStats {
    /// `FrameCount` of the frame read.
    pub frame: u32,
    /// Readbacks received.
    pub updates: u64,
    /// Live particles (drawn).
    pub alive: u32,
    /// Inversions in the order of the drawn keys (0 with `BackToFront`).
    pub inversions: u32,
    /// Particles below the visible floor after collision (with `ParticleCollision::floor`).
    pub tunnel: u32,
    /// Spawns since the start.
    pub born: u32,
    /// Deaths written as sub-emitter events since the start (only in an effect with children).
    pub deaths: u32,
}

/// An effect's CPU state (rate accumulator and the history of requested spawns).
#[derive(Component, Default, Debug)]
pub struct VfxRuntime {
    acc: f32,
    /// `(FrameCount, spawns requested up to it)`, for the last frames.
    history: VecDeque<(u32, u64)>,
    total: u64,
}

impl VfxRuntime {
    /// Spawns requested up to `FrameCount` `frame` (within the last 240 frames), for checking
    /// counts read via `CpuMirror` against their [`CpuMirror::frame`].
    ///
    /// [`CpuMirror::frame`]: prism_gpu::CpuMirror::frame
    pub fn spawned_until(&self, frame: u32) -> Option<u64> {
        self.history
            .iter()
            .rev()
            .find(|(f, _)| *f <= frame)
            .map(|(_, t)| *t)
    }

    /// Spawns requested since the start.
    pub fn spawned_total(&self) -> u64 {
        self.total
    }
}

/// The effect's private type and instance.
#[derive(Component)]
struct EffectInstance {
    ty: EmitterType,
    id: Option<InstanceId>,
    /// The sub-emitter link to the parent was made.
    linked: bool,
    /// `ParticleBuffers` was copied to the entity.
    buffers: bool,
}

/// Who owns which private type, for cleanup when an effect is removed.
#[derive(Resource, Default)]
struct Owned(HashMap<Entity, (EmitterType, Option<InstanceId>)>);

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Owned>().add_systems(
        PreUpdate,
        (
            effects.in_set(crate::VfxPlayerSystems::Players),
            (publish, read_stats, cleanup).after(ParticleSystems::Record),
        ),
    );
}

type EffectItem<'a> = (
    Entity,
    &'a mut ParticleEffect,
    &'a GlobalTransform,
    Option<&'a mut EffectInstance>,
    Option<&'a mut VfxRuntime>,
    Option<&'a RenderLayers>,
);

/// Defines the private type and starts the instance of each new effect, then feeds every
/// instance its frame: the clock, the step, the transform and the spawns of the rate accumulator.
#[allow(clippy::too_many_arguments)]
fn effects(
    mut commands: Commands,
    time: Res<Time>,
    mut types: ResMut<ParticleTypes>,
    mut owned: ResMut<Owned>,
    mut effects: Query<EffectItem>,
) {
    let dt = time.delta_secs().min(1.0 / 30.0);
    // Parents first: a child waits until its parent's type and instance exist.
    let ready: HashMap<Entity, (EmitterType, Option<InstanceId>)> = effects
        .iter()
        .filter_map(|(e, _, _, inst, _, _)| inst.map(|i| (e, (i.ty, i.id))))
        .collect();
    for (entity, mut effect, xf, inst, rt, layers) in &mut effects {
        let Some(mut inst) = inst else {
            // A new effect.
            let ty = EmitterType::derived(entity.to_bits(), "effect");
            if types.define(&ty, effect.definition()).is_err() {
                // Not registered: say so once.
                warn_once!(
                    "ParticleEffect on {entity:?}: its module is not registered (call \
                     `add_vfx_module::<M>()`)"
                );
                continue;
            }
            owned.0.insert(entity, (ty, None));
            commands.entity(entity).insert((
                EffectInstance {
                    ty,
                    id: None,
                    linked: false,
                    buffers: false,
                },
                VfxRuntime::default(),
            ));
            if effect.stats {
                commands
                    .entity(entity)
                    .insert(ParticleEffectStats::default());
            }
            continue;
        };
        let Some(mut rt) = rt else { continue };
        types.set_collision(&inst.ty, effect.collision);
        // The sub-emitter link, once the parent's type exists.
        if let Some((parent, n)) = effect.parent
            && !inst.linked
        {
            // The parent's type and instance both exist (the instance the child links to).
            let Some((pty, Some(_))) = ready.get(&parent) else {
                continue;
            };
            if !types.link_parent(&inst.ty, pty, n) {
                continue;
            }
            inst.linked = true;
        }
        rt.acc += effect.spawn_rate.max(0.0) * dt;
        let mut spawn_n = rt.acc.floor() as u32;
        rt.acc -= spawn_n as f32;
        spawn_n += std::mem::take(&mut effect.burst);
        let input = InstanceInput {
            world_from_local: xf.to_matrix(),
            time: time.elapsed_secs(),
            dt,
            paused: false,
            spawning: true,
            visible: true,
            params: [Vec4::ZERO; 4],
            user: 0,
            seed: effect.seed,
            extra_spawns: spawn_n,
            spawn_scale: 1.0,
            layers: layers.cloned().unwrap_or_default(),
        };
        match inst.id {
            Some(id) if types.is_running(id) => {
                types.set_input(id, input);
            }
            Some(_) => {}
            None => {
                if let Ok(id) = types.start(&inst.ty, input) {
                    inst.id = Some(id);
                    owned.0.insert(entity, (inst.ty, Some(id)));
                    // The instance of a parent type is the one its children link to.
                    if let Some((parent, _)) = effect.parent
                        && let Some((_, Some(pid))) = ready.get(&parent)
                    {
                        types.link_instances(*pid, id);
                    }
                }
            }
        }
    }
}

/// Copies the arena's buffers to the effect's entity (tests and tools read them there), and the
/// history of requested spawns to the effect's [`VfxRuntime`].
fn publish(
    mut commands: Commands,
    types: Res<ParticleTypes>,
    mut effects: Query<(Entity, &mut EffectInstance, &mut VfxRuntime)>,
) {
    for (e, mut inst, mut rt) in &mut effects {
        if !inst.buffers
            && let Some(b) = types.buffers(&inst.ty)
        {
            commands.entity(e).insert(b.clone());
            inst.buffers = true;
        }
        if let Some(id) = inst.id
            && let Some(r) = types.report(id)
        {
            rt.total = r.spawned_total;
            // The arena's history is the frames it recorded: the one the counters are read against.
            rt.history = r.history().collect();
        }
    }
}

fn read_stats(
    types: Res<ParticleTypes>,
    mut q: Query<(&EffectInstance, &mut ParticleEffectStats)>,
) {
    for (inst, mut s) in &mut q {
        let Some(c) = types.counters(&inst.ty) else {
            continue;
        };
        if c.updates == s.updates || c.updates == 0 {
            continue;
        }
        *s = ParticleEffectStats {
            frame: c.frame,
            updates: c.updates,
            alive: c.alive,
            inversions: c.inversions,
            tunnel: c.tunnel,
            born: c.born,
            deaths: c.deaths,
        };
    }
}

fn cleanup(
    mut commands: Commands,
    mut removed: RemovedComponents<ParticleEffect>,
    mut owned: ResMut<Owned>,
    mut types: ResMut<ParticleTypes>,
) {
    for e in removed.read() {
        if let Some((ty, id)) = owned.0.remove(&e) {
            if let Some(id) = id {
                types.release(id);
            }
            types.remove(&ty, &mut commands);
        }
    }
}
