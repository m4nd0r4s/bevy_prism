//! The [`ParticleEffect`] component and the systems that drive a `prism_particles` pool from it:
//! the spawn accumulator, the sub-emitter links, the counters read back to the CPU and the
//! cleanup.

use std::any::TypeId;
use std::collections::VecDeque;

use bevy::asset::UntypedHandle;
use bevy::diagnostic::FrameCount;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_compute::GpuCommandQueue;
use prism_gpu::prelude::*;
use prism_particles::types::counters as c;
use prism_particles::{
    ParticleBuffers, ParticleCollision, ParticleJobs, ParticleModule, ParticleRecipes,
    ParticleRender, ParticleSort, ParticleSystems, PoolSpec, StepSpec, create_pool, link_parent,
    queue_step,
};

/// A particle emitter of a module type (`ParticleModule`). The entity's `Transform` is the
/// emitter's (`SpawnInput.origin`/`world_from_local`); particles live in world space.
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct ParticleEffect {
    module: UntypedHandle,
    type_id: TypeId,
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
            module: module.untyped(),
            type_id: TypeId::of::<M>(),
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
    pub fn module(&self) -> &UntypedHandle {
        &self.module
    }

    pub(crate) fn is<M: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<M>()
    }
}

/// An effect's counters read from the GPU ([`ParticleEffect::with_stats`]), all from the same
/// frame.
#[derive(Component, Clone, Copy, Debug, Default)]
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
    frame: u32,
    /// `(FrameCount, spawns requested up to it)`, for the last frames.
    history: VecDeque<(u32, u64)>,
    total: u64,
}

impl VfxRuntime {
    /// Spawns requested up to `FrameCount` `frame` (within the last 240 frames), for checking
    /// counts read via `CpuMirror` against their [`CpuMirror::frame`].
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

/// Who owns what, for cleanup when an effect is removed.
#[derive(Resource, Default)]
struct Owned(HashMap<Entity, Vec<Entity>>);

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Owned>().add_systems(
        PreUpdate,
        (
            link_parents
                .in_set(ParticleSystems::Init)
                .after(init_marker),
            init_marker.in_set(ParticleSystems::Init),
            (read_stats, cleanup).after(ParticleSystems::Record),
        ),
    );
}

/// Ordering point: the `init::<M>` systems run before it.
fn init_marker() {}

pub(crate) fn add_systems<M: ParticleModule>(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            init::<M>.in_set(ParticleSystems::Init).before(init_marker),
            prepare::<M>.in_set(ParticleSystems::Prepare),
        ),
    );
}

/// Creates the pool (buffers, per-camera job, draw entity) of each new effect of type `M`.
fn init<M: ParticleModule>(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut owned: ResMut<Owned>,
    effects: Query<(Entity, &ParticleEffect), Without<ParticleBuffers>>,
) {
    for (entity, e) in &effects {
        if !e.is::<M>() {
            continue;
        }
        let spec = PoolSpec {
            name: M::NAME,
            sort: e.sort,
            collision: e.collision,
            render: e.render.clone(),
        };
        let (b, children) = create_pool::<M>(&mut commands, &mut gpu, &mut meshes, &spec);
        owned.0.insert(entity, children);
        let mut ent = commands.entity(entity);
        if e.stats {
            ent.insert((CpuMirror::new(b.counters()), ParticleEffectStats::default()));
        }
        ent.insert((b, VfxRuntime::default()));
    }
}

/// A parent with children writes death events: an event buffer with the parent's capacity.
fn link_parents(
    mut gpu: GpuAssets,
    children: Query<&ParticleEffect>,
    mut buffers: Query<&mut ParticleBuffers>,
) {
    for e in &children {
        let Some((parent, _)) = e.parent else {
            continue;
        };
        let Ok(mut b) = buffers.get_mut(parent) else {
            continue;
        };
        if !b.has_children() {
            link_parent(&mut gpu, &mut b);
        }
    }
}

/// Prepares the frame's dispatches for effects of type `M`.
#[allow(clippy::too_many_arguments)]
fn prepare<M: ParticleModule>(
    time: Res<Time>,
    frame_count: Res<FrameCount>,
    queue: Option<Res<GpuCommandQueue>>,
    modules: Res<Assets<M>>,
    mut recipes: ResMut<ParticleRecipes>,
    mut effects: Query<(
        Entity,
        &mut ParticleEffect,
        &ParticleBuffers,
        &mut VfxRuntime,
        &GlobalTransform,
    )>,
    parents: Query<&ParticleBuffers>,
    mut jobs: ParticleJobs,
) {
    // Commands from earlier frames still queued (shaders loading): don't stack another one.
    if queue.is_some_and(|q| !q.is_empty()) {
        return;
    }
    let dt = time.delta_secs().min(1.0 / 30.0);
    for (_, mut e, b, mut rt, xf) in &mut effects {
        if !e.is::<M>() {
            continue;
        }
        let Some(module) = modules.get(e.module().id().typed::<M>()) else {
            continue;
        };
        let params = module.params();
        // Sub-emitter: the parent's buffers.
        let parent = match e.parent {
            Some((p, n)) => match parents.get(p) {
                Ok(pb) if pb.has_children() => Some((pb, n)),
                _ => continue,
            },
            None => None,
        };
        rt.frame += 1;
        rt.acc += e.spawn_rate.max(0.0) * dt;
        let mut spawn_n = rt.acc.floor() as u32;
        rt.acc -= spawn_n as f32;
        spawn_n += std::mem::take(&mut e.burst);
        rt.total += u64::from(spawn_n);
        let total = rt.total;
        rt.history.push_back((frame_count.0, total));
        if rt.history.len() > 240 {
            rt.history.pop_front();
        }
        let step = StepSpec {
            spawn_n,
            dt,
            time: time.elapsed_secs(),
            frame: rt.frame,
            seed: e.seed,
            world_from_local: xf.to_matrix(),
            collision: e.collision,
            stats: e.stats,
        };
        queue_step::<M>(&mut recipes, b, params, &step, parent, &mut jobs);
    }
}

fn read_stats(mut q: Query<(&CpuMirror<u32>, &mut ParticleEffectStats), With<ParticleBuffers>>) {
    for (m, mut s) in &mut q {
        if m.updates() == s.updates {
            continue;
        }
        let Some(v) = m.latest() else { continue };
        if v.len() < c::LEN {
            continue;
        }
        *s = ParticleEffectStats {
            frame: m.frame(),
            updates: m.updates(),
            alive: v[c::ALIVE],
            inversions: v[c::INVERSIONS],
            tunnel: v[c::TUNNEL],
            born: v[c::BORN],
            deaths: v[c::DEATHS],
        };
    }
}

fn cleanup(
    mut commands: Commands,
    mut removed: RemovedComponents<ParticleEffect>,
    mut owned: ResMut<Owned>,
) {
    for e in removed.read() {
        for child in owned.0.remove(&e).unwrap_or_default() {
            if let Ok(mut c) = commands.get_entity(child) {
                c.despawn();
            }
        }
    }
}
