//! The GPU side of an emitter type's arena ([`ParticleBuffers`]) and the per-frame recording of
//! its begin, update, spawn, events, compact, sort and draw stages.
//!
//! An **arena** is the memory of one emitter type: one hot buffer, one cold buffer and one free
//! list, cut into **slices** of `stride` slots, one slice per live instance (see
//! [`crate::arena`] for the allocator and the instance table). Every stage is **one dispatch per
//! type**, whatever the number of instances: the kernels find a slot's instance as
//! `slot / stride` and read its transform, time and parameters from the instance table.
//!
//! The recording order across all types of a frame is: begins, updates, spawns, events (children
//! read what their parents wrote this frame), then each type's compact, sort and draw stages.

use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::math::Vec4;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::GpuLayout;
use prism_gpu::prelude::*;
use prism_instances::{GpuInstances, InstanceTransform};
use prism_std::prelude::{ArgsFromCount, Compact, RadixSort, SortScratch};

use crate::emitter::EmitterType;
use crate::kernels::{
    ParticleAlive, ParticleBegin, ParticleCollideKernel, ParticleEventArgs, ParticleGather,
    ParticleKeys, ParticleSim, ParticleSplit,
};
use crate::layout::ParticleLayout;
use crate::module::{ParticleCollide, ParticleModule};
use crate::render::ParticleRender;
use crate::types::{
    DeathEvent, KeyId, ParticleBeginSettings, ParticleCollideSettings, ParticleCore,
    ParticleEventSettings, ParticleFrame, ParticleGatherSettings, ParticleInstance,
    ParticleKeySettings, SpawnRequest, counters as c,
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

/// What the GPU side of a type needs when it is created.
#[derive(Clone, Debug)]
pub struct BufferSpec {
    /// Name for entity names and labels (`embers`).
    pub name: String,
    /// Instance rows (slices) in the arena.
    pub rows: u32,
    /// Slots per slice (see [`slice_stride`]).
    pub stride: u32,
    /// Draw order.
    pub sort: ParticleSort,
    /// Collision response (only with `collide = Depth`).
    pub collision: ParticleCollision,
    /// Drawing (without it, simulation only).
    pub render: Option<ParticleRender>,
}

/// Slots per slice for a per-instance capacity: a power of two from 16 up to 256 (so a workgroup
/// of 256 holds whole slices and aggregates each slice's free list with one atomic), or a multiple
/// of 256 above that. The slots between `capacity` and the stride stay empty.
pub fn slice_stride(capacity: u32) -> u32 {
    let cap = capacity.max(1);
    if cap <= 256 {
        cap.next_power_of_two().max(16)
    } else {
        cap.div_ceil(256) * 256
    }
}

/// A type's GPU buffers (created when the type's arena appears). Tests and examples can read
/// them (via `CpuMirror`).
#[derive(Component, Clone)]
pub struct ParticleBuffers {
    slots: u32,
    stride: u32,
    rows: u32,
    particles: GpuBuffer<ParticleCore>,
    /// The layout's cold buffer, as `vec4`s (see [`ParticleBuffers::looks_as`]).
    looks: GpuBuffer<Vec4>,
    cold_stride: u32,
    iota: Option<GpuBuffer<u32>>,
    dead: GpuBuffer<u32>,
    counters: GpuBuffer<u32>,
    pub(crate) instances: GpuBuffer<ParticleInstance>,
    pub(crate) requests: GpuBuffer<SpawnRequest>,
    events: GpuBuffer<DeathEvent>,
    event_capacity: u32,
    dummy_events: GpuBuffer<DeathEvent>,
    pairs: GpuBuffer<KeyId>,
    flags: GpuBuffer<u32>,
    alive: GpuBuffer<KeyId>,
    count: GpuBuffer<u32>,
    keys: GpuBuffer<u32>,
    vals: GpuBuffer<u32>,
    scratch: Option<SortScratch>,
    args: GpuBuffer<DispatchIndirectArgs>,
    event_args: GpuBuffer<u32>,
    draw: GpuBuffer<InstanceTransform>,
    extras: GpuBuffer<Vec4>,
    write_extras: bool,
    has_children: bool,
    has_view: bool,
    view_job: Option<Entity>,
    draw_entity: Option<Entity>,
}

impl ParticleBuffers {
    /// Total slots of the arena (`rows * stride`).
    pub fn capacity(&self) -> u32 {
        self.slots
    }
    /// Slots per instance slice.
    pub fn stride(&self) -> u32 {
        self.stride
    }
    /// Instance rows (slices) of the arena.
    pub fn rows(&self) -> u32 {
        self.rows
    }
    /// Position, age, velocity and lifetime of each slot (`life <= 0` = dead slot).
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
    /// Counters (indices in [`crate::types::counters`]; row 0 is the type's, row `1 + r` the
    /// instance of table row `r`).
    pub fn counters(&self) -> &GpuBuffer<u32> {
        &self.counters
    }
    /// The instance table, one row per slice.
    pub fn instances(&self) -> &GpuBuffer<ParticleInstance> {
        &self.instances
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
    /// Is the type a parent (does it record death events)?
    pub fn has_children(&self) -> bool {
        self.has_children
    }
    pub(crate) fn events_buffer(&self) -> &GpuBuffer<DeathEvent> {
        &self.events
    }
    /// Capacity of the death-event buffer (0 until the type has a child).
    pub fn event_capacity(&self) -> u32 {
        if self.has_children {
            self.event_capacity
        } else {
            0
        }
    }
}

/// Pool system sets (`PreUpdate`), in this order. Owners of instances (the `VfxPlayer` systems)
/// run between `Tick` and `Init`.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParticleSystems {
    /// Publishes the frame number to [`ParticleTypes`](crate::ParticleTypes).
    Tick,
    /// Creates the buffers of new types.
    Init,
    /// Advances the instances and prepares each type's dispatches.
    Prepare,
    /// Records the dispatches (all phases of all types, in order).
    Record,
}

type Recipe = Box<dyn FnOnce(&mut GpuCommands) + Send + Sync>;

/// The frame's dispatches, per phase (all phases of all types, in this order). Each one remembers
/// the type it belongs to, for the per-type dispatch count of [`crate::ParticleDiagnostics`].
#[derive(Resource, Default)]
pub struct ParticleRecipes {
    begin: Vec<(EmitterType, Recipe)>,
    update: Vec<(EmitterType, Recipe)>,
    spawn: Vec<(EmitterType, Recipe)>,
    events: Vec<(EmitterType, Recipe)>,
    post: Vec<(EmitterType, Recipe)>,
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ParticleRecipes>()
        .configure_sets(
            PreUpdate,
            (
                ParticleSystems::Tick,
                ParticleSystems::Init,
                ParticleSystems::Prepare,
                ParticleSystems::Record,
            )
                .chain(),
        )
        .add_systems(PreUpdate, record.in_set(ParticleSystems::Record));
}

/// The collision jobs of the types (to update their per-frame settings).
#[derive(SystemParam)]
pub struct ParticleJobs<'w, 's> {
    collide: Query<'w, 's, &'static mut ParticleCollideKernel>,
}

fn collide_settings(s: &ParticleCollision, dt: f32, stride: u32) -> ParticleCollideSettings {
    let mut v = ParticleCollideSettings::default();
    v.dt = dt;
    v.bounce = s.bounce;
    v.friction = s.friction;
    v.floor = s.floor.unwrap_or(0.0);
    v.thickness = s.thickness;
    v.has_floor = u32::from(s.floor.is_some());
    v.stride = stride;
    v
}

/// Creates the buffers, the per-camera job and the draw entity of a type of module `M`. Returns
/// the buffers and the entities the type created, which the owner despawns when it goes away.
pub(crate) fn create_buffers<M: ParticleModule>(
    commands: &mut Commands,
    gpu: &mut GpuAssets,
    meshes: &mut Assets<Mesh>,
    spec: &BufferSpec,
    table_len: u32,
    requests_len: u32,
) -> (ParticleBuffers, Vec<Entity>) {
    type Cold<M> = <<M as ParticleModule>::Layout as ParticleLayout>::Cold;
    let info = M::info();
    let rows = spec.rows.max(1);
    let slots = rows * spec.stride;
    let n = u64::from(slots);
    let collide = info.collide == ParticleCollide::Depth;
    let sort = spec.sort == ParticleSort::BackToFront;
    let cold_size = <Cold<M> as GpuLayout>::SIZE;
    assert!(
        cold_size.is_multiple_of(16),
        "the cold struct of layout `{}` is {cold_size} bytes, not a multiple of 16",
        <M::Layout as ParticleLayout>::NAME
    );
    let cold: GpuBuffer<Cold<M>> = gpu.buffer_uninit(n);
    let write_extras = spec.render.as_ref().is_some_and(|r| r.extras);
    let table: Vec<ParticleInstance> = (0..table_len.max(1))
        .map(|i| {
            let mut r = ParticleInstance::default();
            r.index = i;
            r
        })
        .collect();
    let mut b = ParticleBuffers {
        slots,
        stride: spec.stride,
        rows,
        particles: gpu.buffer_uninit(n), // zeroed by wgpu: life = 0 → all dead
        looks: GpuBuffer::from_handle(cold.handle().clone()),
        cold_stride: (cold_size / 16) as u32,
        // No per-camera kernel: `Compact` gathers the live indices directly.
        iota: (!(collide || sort)).then(|| gpu.buffer((0..slots).collect())),
        dead: gpu.buffer_uninit(n),
        counters: gpu.buffer_uninit(c::len(rows as usize) as u64),
        instances: gpu.buffer(table),
        requests: gpu.buffer(vec![SpawnRequest::default(); requests_len.max(1) as usize]),
        events: gpu.buffer(vec![DeathEvent::default()]),
        event_capacity: 0,
        dummy_events: gpu.buffer(vec![DeathEvent::default()]),
        pairs: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
        flags: gpu.buffer_uninit(n),
        alive: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
        count: gpu.buffer(vec![0u32]),
        keys: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
        vals: gpu.buffer_uninit(n),
        scratch: sort.then(|| SortScratch::new(gpu, n, true)),
        args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
        event_args: gpu.indirect_counter(),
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
                    instances: b.instances.clone(),
                    settings: collide_settings(&spec.collision, 0.0, spec.stride),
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
                    instances: b.instances.clone(),
                    settings: ParticleKeySettings::new(spec.stride),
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

/// A type with children (sub-emitters) writes death events: gives it an event buffer with one
/// slot per particle. Idempotent.
pub(crate) fn link_parent(gpu: &mut GpuAssets, parent: &mut ParticleBuffers) {
    if !parent.has_children {
        parent.has_children = true;
        parent.event_capacity = parent.slots;
        parent.events = gpu.buffer_uninit(u64::from(parent.slots));
    }
}

/// A type's parent, as its child's recording needs it.
#[derive(Clone)]
pub(crate) struct ParentLink {
    /// Death events per parent particle.
    pub per_event: u32,
    /// Which of the parent instance's `children` the child's rows are.
    pub slot: u32,
    pub counters: GpuBuffer<u32>,
    pub events: GpuBuffer<DeathEvent>,
    pub event_capacity: u32,
}

/// One frame of a type, as its arena describes it.
#[derive(Clone)]
pub(crate) struct TypeStep {
    pub key: EmitterType,
    /// Instance rows in use (the high-water mark of the allocator).
    pub n_rows: u32,
    /// Spawn threads this frame (the sum of the requests' counts) and requests.
    pub n_spawn: u32,
    pub n_requests: u32,
    pub frame: u32,
    pub seed: u32,
    /// Slots per slice and usable particles per slice.
    pub stride: u32,
    pub cap: u32,
    /// Time step, for the collision thickness.
    pub dt: f32,
    pub collision: ParticleCollision,
    /// Also record the stats stage (`EmitterStats`).
    pub stats: bool,
    pub parent: Option<ParentLink>,
}

/// Queues one frame of the type `b` of module `M`: begin, update, spawns, children's spawns
/// (recorded later), and the compact, sort and draw stages. Each stage is **one dispatch for the
/// whole type**.
pub(crate) fn queue_type<M: ParticleModule>(
    recipes: &mut ParticleRecipes,
    b: &ParticleBuffers,
    params: M::Params,
    step: &TypeStep,
    jobs: &mut ParticleJobs,
) {
    if step.n_rows == 0 {
        return;
    }
    if let Some(job) = b.view_job
        && let Ok(mut k) = jobs.collide.get_mut(job)
    {
        let s = collide_settings(&step.collision, step.dt, step.stride);
        if k.settings.dt != s.dt || k.settings.bounce != s.bounce {
            k.settings = s;
        } else {
            k.bypass_change_detection().settings = s;
        }
    }
    let flags = u32::from(b.has_children) | (u32::from(b.has_view) << 1);
    let mut frame = ParticleFrame::default();
    frame.frame = step.frame;
    frame.phase = 2;
    frame.n_spawn = step.n_spawn;
    frame.n_requests = step.n_requests;
    frame.n_slots = step.n_rows * step.stride;
    frame.stride = step.stride;
    frame.cap = step.cap;
    frame.seed = step.seed;
    frame.flags = flags;
    let events = if b.has_children {
        b.events.clone()
    } else {
        b.dummy_events.clone()
    };
    let sim = ParticleSim::<M> {
        particles: b.particles.clone(),
        looks: b.looks_as::<M::Layout>(),
        dead: b.dead.clone(),
        counters: b.counters.clone(),
        instances: b.instances.clone(),
        events,
        requests: b.requests.clone(),
        flags: b.flags.clone(),
        params,
        frame,
        _m: PhantomData,
    };
    let key = step.key;
    let st = GpuStage::FrameStart;
    {
        let k = ParticleBegin {
            counters: b.counters.clone(),
            instances: b.instances.clone(),
            settings: ParticleBeginSettings::new(step.n_rows),
        };
        let n = step.n_rows + 1;
        recipes.begin.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(k).threads(n).stage(st);
            }),
        ));
    }
    {
        let k = sim.clone();
        let n = step.n_rows * step.stride;
        recipes.update.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(k).threads(n).stage(st);
            }),
        ));
    }
    if step.n_spawn > 0 {
        let mut k = sim.clone();
        k.frame.phase = 1;
        let n = step.n_spawn;
        recipes.spawn.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(k).threads(n).stage(st);
            }),
        ));
    }
    if let Some(p) = &step.parent {
        let mut k = sim.clone();
        k.frame.phase = 3;
        k.frame.per_event = p.per_event;
        k.frame.link_slot = p.slot;
        k.events = p.events.clone();
        let args = b.event_args.clone();
        let ea = ParticleEventArgs {
            counters: b.counters.clone(),
            parent_counters: p.counters.clone(),
            args: args.clone(),
            settings: ParticleEventSettings::new(p.event_capacity),
        };
        recipes.events.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(ea).threads(1).stage(st);
                gpu.dispatch(k).indirect(&args, 0).stage(st);
            }),
        ));
    }
    let b2 = b.clone();
    let stats = step.stats;
    recipes
        .post
        .push((key, Box::new(move |gpu| post(gpu, &b2, stats))));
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
    // Unsorted, the "keys" are the compacted indices (ascending: 0 inversions).
    let keys = if b.iota.is_some() { &b.vals } else { &b.keys };
    let gather = ParticleGather {
        particles: b.particles.clone(),
        looks: b.looks.clone(),
        vals: b.vals.clone(),
        count: b.count.clone(),
        draw: b.draw.clone(),
        extras: b.extras.clone(),
        keys: keys.clone(),
        counters: b.counters.clone(),
        settings: ParticleGatherSettings::new(
            b.cold_stride,
            u32::from(b.write_extras),
            u32::from(stats),
        ),
    };
    gpu.dispatch(gather).indirect(&b.args, 0).stage(st);
    if stats {
        let alive = ParticleAlive {
            count: b.count.clone(),
            counters: b.counters.clone(),
        };
        gpu.dispatch(alive).threads(1).stage(st);
    }
}

/// Records all phases of all types, in order: begins, updates, spawns, events (children read
/// what their parents wrote this frame) and the rest. Counts the dispatches each type recorded.
fn record(
    mut gpu: GpuCommands,
    mut recipes: ResMut<ParticleRecipes>,
    mut diag: ResMut<crate::arena::ParticleDiagnostics>,
) {
    let r = &mut *recipes;
    diag.begin_frame();
    for list in [
        &mut r.begin,
        &mut r.update,
        &mut r.spawn,
        &mut r.events,
        &mut r.post,
    ] {
        for (key, f) in list.drain(..) {
            let before = gpu.pending();
            f(&mut gpu);
            diag.add_dispatches(key, gpu.pending().saturating_sub(before) as u32);
        }
    }
}
