//! A pool: a module's particle buffers, and the per-frame recording of its spawn, update, collide,
//! sort, compact and draw stages.
//!
//! The pool is the simulation primitive. Something above it (`prism_vfx`'s `ParticleEffect`
//! today, the instance arena of the next sessions) decides **what to spawn and when**: it creates
//! the pool with [`create_pool`], and every frame describes the step with a [`StepSpec`] and calls
//! [`queue_step`]. The pool records, for all pools of all modules, in this order: begins, spawns,
//! updates, events (children read what their parents wrote this frame), then the compact, sort and
//! draw stages.

use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::math::Vec4;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::GpuLayout;
use prism_gpu::prelude::*;
use prism_instances::{GpuInstances, InstanceTransform};
use prism_std::prelude::{ArgsFromCount, Compact, RadixSort, SortScratch};

use crate::kernels::{
    ParticleBegin, ParticleCollideKernel, ParticleGather, ParticleKeys, ParticleSim, ParticleSplit,
    ParticleStats,
};
use crate::layout::ParticleLayout;
use crate::module::{ParticleCollide, ParticleModule};
use crate::render::ParticleRender;
use crate::types::{
    KeyId, Particle, ParticleCollideSettings, ParticleCore, ParticleFrame, ParticleGatherSettings,
    counters as c,
};

/// Particle draw order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParticleSort {
    /// Unsorted (additive, or opaque).
    #[default]
    None,
    /// Back to front by distance to the camera (`RadixSort` on the GPU), for alpha blending.
    BackToFront,
}

/// Response to depth collision (`#[particles(collide = Depth)]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleCollision {
    /// Fraction of the normal velocity returned on bounce.
    pub bounce: f32,
    /// Fraction of the tangential velocity lost on bounce.
    pub friction: f32,
    /// Minimum thickness (m) behind the surface that still counts as "just passed through".
    pub thickness: f32,
    /// Scene floor height: a particle below it where the depth sees nothing (off screen, behind
    /// an object) dies, and the `tunnel` counter counts the ones that ended up below the visible
    /// floor.
    pub floor: Option<f32>,
}

impl Default for ParticleCollision {
    fn default() -> Self {
        Self {
            bounce: 0.35,
            friction: 0.15,
            thickness: 0.3,
            floor: None,
        }
    }
}

/// What a pool needs when it is created.
#[derive(Clone, Debug)]
pub struct PoolSpec {
    /// Name for entity names and labels (`embers`).
    pub name: &'static str,
    /// Draw order.
    pub sort: ParticleSort,
    /// Collision response (only with `collide = Depth`).
    pub collision: ParticleCollision,
    /// Drawing (without it, simulation only).
    pub render: Option<ParticleRender>,
}

/// A pool's GPU buffers (created when the pool appears). Tests and examples can read them (via
/// `CpuMirror`).
#[derive(Component, Clone)]
pub struct ParticleBuffers {
    capacity: u32,
    particles: GpuBuffer<ParticleCore>,
    /// The layout's cold buffer, as `vec4`s (see [`ParticleBuffers::looks_as`]).
    looks: GpuBuffer<Vec4>,
    cold_stride: u32,
    iota: Option<GpuBuffer<u32>>,
    dead: GpuBuffer<u32>,
    counters: GpuBuffer<u32>,
    events: GpuBuffer<Particle>,
    dummy_particles: GpuBuffer<Particle>,
    dummy_counters: GpuBuffer<u32>,
    pairs: GpuBuffer<KeyId>,
    flags: GpuBuffer<u32>,
    alive: GpuBuffer<KeyId>,
    count: GpuBuffer<u32>,
    keys: GpuBuffer<u32>,
    vals: GpuBuffer<u32>,
    scratch: Option<SortScratch>,
    args: GpuBuffer<DispatchIndirectArgs>,
    event_args: GpuBuffer<DispatchIndirectArgs>,
    draw: GpuBuffer<InstanceTransform>,
    extras: GpuBuffer<Vec4>,
    write_extras: bool,
    has_children: bool,
    has_view: bool,
    view_job: Option<Entity>,
    draw_entity: Option<Entity>,
}

impl ParticleBuffers {
    /// Capacity.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }
    /// Position, age, velocity and lifetime of each slot (`life <= 0` = dead).
    pub fn particles(&self) -> &GpuBuffer<ParticleCore> {
        &self.particles
    }
    /// The cold buffer (color, size, rotation and the custom fields of each slot) as a
    /// `GpuBuffer<L::Cold>`; `L` is the module's layout.
    pub fn looks_as<L: ParticleLayout>(&self) -> GpuBuffer<L::Cold> {
        GpuBuffer::from_handle(self.looks.handle().clone())
    }
    /// Size of one cold element, in `vec4`s.
    pub fn cold_stride(&self) -> u32 {
        self.cold_stride
    }
    /// Counters (indices in [`crate::types::counters`]).
    pub fn counters(&self) -> &GpuBuffer<u32> {
        &self.counters
    }
    /// Live count from `Compact` (`[0]`), the one used for drawing.
    pub fn count(&self) -> &GpuBuffer<u32> {
        &self.count
    }
    /// Keys in draw order (the first `count`).
    pub fn keys(&self) -> &GpuBuffer<u32> {
        &self.keys
    }
    /// The drawn instances (the first `count`).
    pub fn draw(&self) -> &GpuBuffer<InstanceTransform> {
        &self.draw
    }
    /// The per-particle extras (`ParticleMaterial::EXTRAS`), in draw order: `(rotation, life01,
    /// age, id bits)`. A one-element dummy when the material does not ask for them.
    pub fn extras(&self) -> &GpuBuffer<Vec4> {
        &self.extras
    }
    /// The draw entity (`GpuInstances` + `InstancedMaterial`), if there is a [`ParticleRender`].
    pub fn draw_entity(&self) -> Option<Entity> {
        self.draw_entity
    }
    /// Is the pool a parent (does it record death events)?
    pub fn has_children(&self) -> bool {
        self.has_children
    }
}

/// Pool system sets (`PreUpdate`).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParticleSystems {
    /// Creates the buffers of new pools.
    Init,
    /// Prepares each pool's dispatches.
    Prepare,
    /// Records the dispatches (all phases of all pools, in order).
    Record,
}

type Recipe = Box<dyn FnOnce(&mut GpuCommands) + Send + Sync>;

/// The frame's dispatches, per phase (all phases of all pools, in this order).
#[derive(Resource, Default)]
pub struct ParticleRecipes {
    begin: Vec<Recipe>,
    spawn: Vec<Recipe>,
    update: Vec<Recipe>,
    events: Vec<Recipe>,
    post: Vec<Recipe>,
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ParticleRecipes>()
        .configure_sets(
            PreUpdate,
            (
                ParticleSystems::Init,
                ParticleSystems::Prepare,
                ParticleSystems::Record,
            )
                .chain(),
        )
        .add_systems(PreUpdate, record.in_set(ParticleSystems::Record));
}

/// The collision jobs of the pools (to update their per-frame settings).
#[derive(SystemParam)]
pub struct ParticleJobs<'w, 's> {
    collide: Query<'w, 's, &'static mut ParticleCollideKernel>,
}

fn collide_settings(s: &ParticleCollision, dt: f32) -> ParticleCollideSettings {
    let mut v = ParticleCollideSettings::default();
    v.dt = dt;
    v.bounce = s.bounce;
    v.friction = s.friction;
    v.floor = s.floor.unwrap_or(0.0);
    v.thickness = s.thickness;
    v.has_floor = u32::from(s.floor.is_some());
    v
}

/// Creates the buffers, the per-camera job and the draw entity of a pool of module `M`. Returns
/// the buffers (a component for the owner's entity) and the entities the pool created, which the
/// owner despawns when it goes away.
pub fn create_pool<M: ParticleModule>(
    commands: &mut Commands,
    gpu: &mut GpuAssets,
    meshes: &mut Assets<Mesh>,
    spec: &PoolSpec,
) -> (ParticleBuffers, Vec<Entity>) {
    type Cold<M> = <<M as ParticleModule>::Layout as ParticleLayout>::Cold;
    let info = M::info();
    let cap = info.capacity.max(1);
    let n = u64::from(cap);
    let collide = info.collide == ParticleCollide::Depth;
    let sort = spec.sort == ParticleSort::BackToFront;
    let mut init_counters = vec![0u32; c::LEN];
    init_counters[c::DEAD] = cap;
    let cold_size = <Cold<M> as GpuLayout>::SIZE;
    assert!(
        cold_size.is_multiple_of(16),
        "the cold struct of layout `{}` is {cold_size} bytes, not a multiple of 16",
        <M::Layout as ParticleLayout>::NAME
    );
    let cold: GpuBuffer<Cold<M>> = gpu.buffer_uninit(n);
    let write_extras = spec.render.as_ref().is_some_and(|r| r.extras);
    let mut b = ParticleBuffers {
        capacity: cap,
        particles: gpu.buffer_uninit(n), // zeroed by wgpu: life = 0 → all dead
        looks: GpuBuffer::from_handle(cold.handle().clone()),
        cold_stride: (cold_size / 16) as u32,
        // No per-camera kernel: `Compact` gathers the live indices directly.
        iota: (!(collide || sort)).then(|| gpu.buffer((0..cap).collect())),
        dead: gpu.buffer((0..cap).collect()),
        counters: gpu.buffer(init_counters),
        events: gpu.buffer(vec![Particle::default()]),
        dummy_particles: gpu.buffer(vec![Particle::default()]),
        dummy_counters: gpu.buffer(vec![0u32; c::LEN]),
        pairs: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
        flags: gpu.buffer_uninit(n),
        alive: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
        count: gpu.buffer(vec![0u32]),
        keys: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
        vals: gpu.buffer_uninit(n),
        scratch: sort.then(|| SortScratch::new(gpu, n, true)),
        args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
        event_args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
        draw: gpu.buffer_uninit(n),
        extras: if write_extras {
            gpu.buffer_uninit(n)
        } else {
            gpu.buffer(vec![Vec4::ZERO])
        },
        write_extras,
        has_children: false,
        has_view: collide || sort,
        view_job: None,
        draw_entity: None,
    };
    let mut owned = Vec::new();
    if collide {
        let job = commands
            .spawn((
                ParticleCollideKernel {
                    particles: b.particles.clone(),
                    pairs: b.pairs.clone(),
                    flags: b.flags.clone(),
                    counters: b.counters.clone(),
                    settings: collide_settings(&spec.collision, 0.0),
                    view: ViewBinding,
                    depth: ViewBinding,
                    normal: ViewBinding,
                },
                Dispatch::per_element(&b.particles),
                GpuStage::AfterPrepass,
                Name::new(format!("prism_particles: {} (collision)", spec.name)),
            ))
            .id();
        b.view_job = Some(job);
        owned.push(job);
    } else if sort {
        let job = commands
            .spawn((
                ParticleKeys {
                    particles: b.particles.clone(),
                    pairs: b.pairs.clone(),
                    flags: b.flags.clone(),
                    view: ViewBinding,
                },
                Dispatch::per_element(&b.particles),
                GpuStage::AfterPrepass,
                Name::new(format!("prism_particles: {} (keys)", spec.name)),
            ))
            .id();
        b.view_job = Some(job);
        owned.push(job);
    }
    if let Some(render) = spec.render.clone() {
        let quad = meshes.add(Rectangle::new(1.0, 1.0));
        let draw = b.draw.clone();
        let extras = b.extras.clone();
        let count = b.count.clone();
        let id = commands
            .spawn((
                Mesh3d(quad),
                GpuInstances::indirect_at(&draw, &count, 0),
                Transform::IDENTITY,
                Name::new(format!("prism_particles: {} (draw)", spec.name)),
            ))
            .id();
        commands.queue(move |world: &mut World| {
            let material = (render.install)(world, &draw, &extras);
            if let Ok(mut ent) = world.get_entity_mut(id) {
                ent.insert(material);
            }
        });
        b.draw_entity = Some(id);
        owned.push(id);
    }
    (b, owned)
}

/// A pool with children (sub-emitters) writes death events: gives it an event buffer with its
/// capacity. Idempotent.
pub fn link_parent(gpu: &mut GpuAssets, parent: &mut ParticleBuffers) {
    if !parent.has_children {
        parent.has_children = true;
        parent.events = gpu.buffer_uninit(u64::from(parent.capacity));
    }
}

/// One frame of a pool, as its owner describes it.
#[derive(Clone, Copy, Debug)]
pub struct StepSpec {
    /// Particles to spawn this frame.
    pub spawn_n: u32,
    /// Time step (s).
    pub dt: f32,
    /// Time (s).
    pub time: f32,
    /// Simulation frame of the pool (increments every step; seeds the hashes).
    pub frame: u32,
    /// Pool seed.
    pub seed: u32,
    /// The emitter's transform (`SpawnInput.origin`, `SpawnInput.world_from_local`).
    pub world_from_local: Mat4,
    /// Collision response of this frame.
    pub collision: ParticleCollision,
    /// Also record the stats stage (`ParticleEffectStats`).
    pub stats: bool,
}

/// Queues one frame of the pool `b` of module `M` (spawns, update, children's spawns, compact,
/// sort and draw). `parent`: the parent pool and the number of children per death
/// (sub-emitter).
pub fn queue_step<M: ParticleModule>(
    recipes: &mut ParticleRecipes,
    b: &ParticleBuffers,
    params: M::Params,
    step: &StepSpec,
    parent: Option<(&ParticleBuffers, u32)>,
    jobs: &mut ParticleJobs,
) {
    if let Some(job) = b.view_job
        && let Ok(mut k) = jobs.collide.get_mut(job)
    {
        let s = collide_settings(&step.collision, step.dt);
        if k.settings.dt != s.dt || k.settings.bounce != s.bounce {
            k.settings = s;
        } else {
            k.bypass_change_detection().settings = s;
        }
    }
    let flags = u32::from(b.has_children) | (u32::from(b.has_view) << 1);
    let mut frame = ParticleFrame::default();
    frame.world_from_local = step.world_from_local;
    frame.dt = step.dt;
    frame.time = step.time;
    frame.frame = step.frame;
    frame.phase = 2;
    frame.spawn_n = step.spawn_n;
    frame.seed = step.seed;
    frame.per_event = parent.map_or(0, |p| p.1);
    frame.flags = flags;
    let (pe, pc) = parent.map_or(
        (b.dummy_particles.clone(), b.dummy_counters.clone()),
        |(p, _)| (p.events.clone(), p.counters.clone()),
    );
    let sim = ParticleSim::<M> {
        particles: b.particles.clone(),
        looks: b.looks_as::<M::Layout>(),
        dead: b.dead.clone(),
        counters: b.counters.clone(),
        events: b.events.clone(),
        parent_events: pe,
        parent_counters: pc.clone(),
        flags: b.flags.clone(),
        params,
        frame,
        _m: PhantomData,
    };
    let st = GpuStage::FrameStart;
    let counters = b.counters.clone();
    recipes.begin.push(Box::new(move |gpu| {
        gpu.dispatch(ParticleBegin { counters })
            .threads(1)
            .stage(st);
    }));
    if step.spawn_n > 0 {
        let mut k = sim.clone();
        k.frame.phase = 1;
        let n = step.spawn_n;
        recipes.spawn.push(Box::new(move |gpu| {
            gpu.dispatch(k).threads(n).stage(st);
        }));
    }
    {
        let k = sim.clone();
        let particles = b.particles.clone();
        recipes.update.push(Box::new(move |gpu| {
            gpu.dispatch(k).per_element(&particles).stage(st);
        }));
    }
    if parent.is_some() {
        let mut k = sim.clone();
        k.frame.phase = 3;
        let args = b.event_args.clone();
        recipes.events.push(Box::new(move |gpu| {
            gpu.run(ArgsFromCount::new(&pc, &args, 256).count_index(c::EVENTS as u32))
                .stage(st);
            gpu.dispatch(k).indirect(&args, 0).stage(st);
        }));
    }
    let b2 = b.clone();
    let stats = step.stats;
    recipes
        .post
        .push(Box::new(move |gpu| post(gpu, &b2, stats)));
}

/// Live → (order) → instances.
fn post(gpu: &mut GpuCommands, b: &ParticleBuffers, stats: bool) {
    let st = if b.has_view {
        GpuStage::AfterPrepass
    } else {
        GpuStage::FrameStart
    };
    if let Some(iota) = &b.iota {
        // Unsorted: the live indices go straight into `vals`.
        gpu.run(Compact::new(iota, &b.flags, &b.vals, &b.count))
            .stage(st);
    } else {
        gpu.run(Compact::new(&b.pairs, &b.flags, &b.alive, &b.count))
            .stage(st);
        let split = ParticleSplit {
            alive: b.alive.clone(),
            count: b.count.clone(),
            keys: b.keys.clone(),
            vals: b.vals.clone(),
        };
        gpu.dispatch(split).per_element(&b.keys).stage(st);
        if let Some(scratch) = &b.scratch {
            gpu.run(RadixSort::new(&b.keys, scratch).values(&b.vals))
                .stage(st);
        }
    }
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 256))
        .stage(st);
    let gather = ParticleGather {
        particles: b.particles.clone(),
        looks: b.looks.clone(),
        vals: b.vals.clone(),
        count: b.count.clone(),
        draw: b.draw.clone(),
        extras: b.extras.clone(),
        settings: ParticleGatherSettings::new(b.cold_stride, u32::from(b.write_extras)),
    };
    gpu.dispatch(gather).indirect(&b.args, 0).stage(st);
    if stats {
        // Unsorted, the "keys" are the compacted indices (ascending: 0 inversions).
        let keys = if b.iota.is_some() { &b.vals } else { &b.keys };
        let s = ParticleStats {
            keys: keys.clone(),
            count: b.count.clone(),
            counters: b.counters.clone(),
        };
        gpu.dispatch(s).per_element(keys).stage(st);
    }
}

/// Records all phases of all pools, in order: begins, spawns, updates, events (children read
/// what their parents wrote this frame) and the rest.
fn record(mut gpu: GpuCommands, mut recipes: ResMut<ParticleRecipes>) {
    let r = &mut *recipes;
    for list in [
        &mut r.begin,
        &mut r.spawn,
        &mut r.update,
        &mut r.events,
        &mut r.post,
    ] {
        for f in list.drain(..) {
            f(&mut gpu);
        }
    }
}
