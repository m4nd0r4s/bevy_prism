//! The GPU side of an emitter type's arena ([`ParticleBuffers`]) and the per-frame recording of
//! its begin, update, spawn, events and draw stages.
//!
//! An **arena** is the memory of one emitter type: one hot buffer, one cold buffer and one free
//! list, cut into **slices** of `stride` slots, one slice per live instance (see
//! [`crate::arena`] for the allocator and the instance table). Every stage is **one dispatch per
//! type**, whatever the number of instances: the kernels find a slot's instance as
//! `slot / stride` and read its transform, time and parameters from the instance table.
//!
//! The recording order across all types of a frame is: begins, updates, spawns, events (children
//! read what their parents wrote this frame), then each type's draw stages. The draw stages
//! depend on how the type is drawn (a [`Chain`]):
//!
//! | Chain | When | Dispatches after the spawn |
//! |---|---|---|
//! | `Build` | unsorted, no collision | **1**: the build kernel compacts the live slots and writes their draw records at once |
//! | `View` | `BackToFront`, or collision | per camera: the keys (or collision) kernel compacts and keys, then finish, the radix sort (sorted only) and the gather |
//! | `Ribbon` | the ribbon renderer | collect, finish, sort, rekey, sort, gather |
//!
//! The `View` chain runs once **per camera** (the commands are `per_camera`), so each camera draws
//! its own order.

use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::math::Vec4;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::GpuLayout;
use prism_gpu::prelude::*;
use prism_instances::{GpuInstances, InstanceTransform};
use prism_std::prelude::{RadixSort, SortScratch};

use crate::emitter::EmitterType;
use crate::kernels::{
    ParticleAlive, ParticleBegin, ParticleBuild, ParticleCollideKernel, ParticleEventArgs,
    ParticleFinish, ParticleGather, ParticleKeys, ParticleRibbonCollect, ParticleRibbonRekey,
    ParticleSim,
};
use crate::layout::{ParticleLayout, Role};
use crate::module::{ParticleCollide, ParticleModule};
use crate::render::{DrawBuffers, ParticleRender, ParticleShape, RenderInfo};
use crate::types::{
    DeathEvent, ParticleBeginSettings, ParticleCollideSettings, ParticleCore,
    ParticleEventSettings, ParticleFinishSettings, ParticleFrame, ParticleGatherSettings,
    ParticleInstance, ParticleViewSettings, SpawnRequest, counters as c,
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
    /// The type declares bounds: the per-camera kernels cull the instances outside their view.
    pub cull: bool,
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

/// How a type's draw list is built (see the [module](self)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chain {
    /// Unsorted, no collision: one fused kernel (compaction and gather).
    Build,
    /// A per-camera kernel (the sort key, or the collision) and the finish and gather kernels,
    /// with a radix sort when `sorted`.
    View {
        /// Back-to-front by depth.
        sorted: bool,
    },
    /// Ribbons: ordered by `(ribbon_id, ribbon_order)`.
    Ribbon,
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
    dead: GpuBuffer<u32>,
    counters: GpuBuffer<u32>,
    pub(crate) instances: GpuBuffer<ParticleInstance>,
    pub(crate) requests: GpuBuffer<SpawnRequest>,
    /// The triangle table of the module's `#[mesh_sampler]` (a one-triangle dummy without one).
    pub(crate) surface: GpuBuffer<Vec4>,
    events: GpuBuffer<DeathEvent>,
    event_capacity: u32,
    dummy_events: GpuBuffer<DeathEvent>,
    /// `[work, final]`: the cell the per-slot kernels append to, and the one the finish kernel
    /// publishes for the draw.
    count: GpuBuffer<u32>,
    keys: GpuBuffer<u32>,
    vals: GpuBuffer<u32>,
    scratch: Option<SortScratch>,
    args: GpuBuffer<DispatchIndirectArgs>,
    event_args: GpuBuffer<u32>,
    draw: GpuBuffer<InstanceTransform>,
    extras: GpuBuffer<Vec4>,
    chain: Chain,
    /// The draw kernels' settings, with the layout's role offsets.
    settings: ParticleGatherSettings,
    has_children: bool,
    view_job: Option<Entity>,
    /// The graph label of the view job (the finish kernel runs after it).
    view_label: Option<String>,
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
    /// The draw counts, `[work, final]`: an unsorted type's draw count is `[0]`; a type with a
    /// per-camera kernel or ribbons publishes the one it draws in `[1]`.
    pub fn count(&self) -> &GpuBuffer<u32> {
        &self.count
    }
    /// Keys in draw order (the first `count`; a one-element dummy for a type that is not sorted).
    pub fn keys(&self) -> &GpuBuffer<u32> {
        &self.keys
    }
    /// The drawn instances (the first `count`).
    pub fn draw(&self) -> &GpuBuffer<InstanceTransform> {
        &self.draw
    }
    /// The per-particle extras and attributes (`ParticleMaterial::EXTRAS` and `ATTRS`), in draw
    /// order: `(rotation, life01, age, id bits)` and, with the attributes, `(velocity, frame)` and
    /// `(axis, group bits)`. A one-element dummy when the material does not ask for them.
    pub fn extras(&self) -> &GpuBuffer<Vec4> {
        &self.extras
    }
    /// How the draw list is built.
    pub fn chain(&self) -> Chain {
        self.chain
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
    /// The draw stages, with the dispatches the type's per-camera job adds (1 with one).
    post: Vec<(EmitterType, Recipe, u32)>,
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

/// The per-camera jobs of the types (to update their per-frame settings).
#[derive(SystemParam)]
pub struct ParticleJobs<'w, 's> {
    collide: Query<'w, 's, &'static mut ParticleCollideKernel>,
    keys: Query<'w, 's, &'static mut ParticleKeys>,
}

fn collide_settings(
    s: &ParticleCollision,
    dt: f32,
    view: ParticleViewSettings,
) -> ParticleCollideSettings {
    let mut v = ParticleCollideSettings::default();
    v.dt = dt;
    v.bounce = s.bounce;
    v.friction = s.friction;
    v.floor = s.floor.unwrap_or(0.0);
    v.thickness = s.thickness;
    v.has_floor = u32::from(s.floor.is_some());
    v.stride = view.stride;
    v.n_slots = view.n_slots;
    v.cull = view.cull;
    v.sorted = view.sorted;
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
    let desc = <M::Layout as ParticleLayout>::desc();
    let roles = desc.role_offsets();
    let rows = spec.rows.max(1);
    let slots = rows * spec.stride;
    let n = u64::from(slots);
    let collide = info.collide == ParticleCollide::Depth;
    let shape = spec.render.as_ref().map(ParticleRender::shape);
    let ribbon = shape == Some(ParticleShape::Ribbon);
    let sorted = spec.sort == ParticleSort::BackToFront && !ribbon;
    let chain = if ribbon {
        Chain::Ribbon
    } else if collide || sorted {
        Chain::View { sorted }
    } else {
        Chain::Build
    };
    let cold_size = <Cold<M> as GpuLayout>::SIZE;
    assert!(
        cold_size.is_multiple_of(16),
        "the cold struct of layout `{}` is {cold_size} bytes, not a multiple of 16",
        <M::Layout as ParticleLayout>::NAME
    );
    let cold: GpuBuffer<Cold<M>> = gpu.buffer_uninit(n);
    let extras_mode = spec
        .render
        .as_ref()
        .map_or(0, |r| r.extras_mode(desc.has_role(Role::Frame)));
    let table: Vec<ParticleInstance> = (0..table_len.max(1))
        .map(|i| {
            let mut r = ParticleInstance::default();
            r.index = i;
            r
        })
        .collect();
    let keyed = chain != Chain::Build && (sorted || ribbon);
    let compacts = chain != Chain::Build;
    let settings = ParticleGatherSettings::new(
        (cold_size / 16) as u32,
        extras_mode,
        0,
        spec.stride,
        slots,
        roles.axis,
        roles.frame,
        match shape {
            Some(ParticleShape::Ribbon) => roles.ribbon_id,
            _ => roles.mesh_index,
        },
        roles.ribbon_id,
        roles.ribbon_order,
        u32::from(compacts),
    );
    let mut b = ParticleBuffers {
        slots,
        stride: spec.stride,
        rows,
        particles: gpu.buffer_uninit(n), // zeroed by wgpu: life = 0 → all dead
        looks: GpuBuffer::from_handle(cold.handle().clone()),
        cold_stride: (cold_size / 16) as u32,
        dead: gpu.buffer_uninit(n),
        counters: gpu.buffer_uninit(c::len(rows as usize) as u64),
        instances: gpu.buffer(table),
        requests: gpu.buffer(vec![SpawnRequest::default(); requests_len.max(1) as usize]),
        surface: gpu.buffer(crate::mesh_surface::empty_table()),
        events: gpu.buffer(vec![DeathEvent::default()]),
        event_capacity: 0,
        dummy_events: gpu.buffer(vec![DeathEvent::default()]),
        count: gpu.buffer(vec![0u32; 2]),
        keys: gpu.buffer_uninit(if keyed { n } else { 1 }),
        vals: gpu.buffer_uninit(if compacts { n } else { 1 }),
        scratch: keyed.then(|| SortScratch::new(gpu, n, true)),
        args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
        event_args: gpu.indirect_counter(),
        // One more than the slots: the gather kernel marks the end of the list (a ribbon's
        // vertex hook reads the instance after its own).
        draw: gpu.buffer_uninit(n + 1),
        extras: if extras_mode > 0 {
            gpu.buffer_uninit((n + 1) * u64::from(extras_mode))
        } else {
            gpu.buffer(vec![Vec4::ZERO])
        },
        chain,
        settings,
        has_children: false,
        view_job: None,
        view_label: None,
        draw_entity: None,
    };
    let mut owned = Vec::new();
    if let Chain::View { sorted } = chain {
        let label = format!("prism_particles: {} (view)", spec.name);
        let view =
            ParticleViewSettings::new(spec.stride, slots, u32::from(spec.cull), u32::from(sorted));
        let job = if collide {
            commands
                .spawn((
                    ParticleCollideKernel {
                        particles: b.particles.clone(),
                        keys: b.keys.clone(),
                        vals: b.vals.clone(),
                        count: b.count.clone(),
                        counters: b.counters.clone(),
                        instances: b.instances.clone(),
                        settings: collide_settings(&spec.collision, 0.0, view),
                        view: ViewBinding,
                        depth: ViewBinding,
                        normal: ViewBinding,
                    },
                    Dispatch::per_element(&b.particles),
                    GpuStage::AfterPrepass,
                    GpuLabel::new(label.clone()),
                    Name::new(format!("prism_particles: {} (collision)", spec.name)),
                ))
                .id()
        } else {
            commands
                .spawn((
                    ParticleKeys {
                        particles: b.particles.clone(),
                        keys: b.keys.clone(),
                        vals: b.vals.clone(),
                        count: b.count.clone(),
                        instances: b.instances.clone(),
                        settings: view,
                        view: ViewBinding,
                    },
                    Dispatch::per_element(&b.particles),
                    GpuStage::AfterPrepass,
                    GpuLabel::new(label.clone()),
                    Name::new(format!("prism_particles: {} (keys)", spec.name)),
                ))
                .id()
        };
        b.view_job = Some(job);
        b.view_label = Some(label);
        owned.push(job);
    }
    if let Some(render) = spec.render.clone() {
        let mesh = render
            .mesh
            .clone()
            .unwrap_or_else(|| meshes.add(Rectangle::new(1.0, 1.0)));
        let draw = b.draw.clone();
        let extras = b.extras.clone();
        // An unsorted type draws the work cell, a type with a finish kernel the final one.
        let offset = if compacts { 4 } else { 0 };
        let id = commands
            .spawn((
                Mesh3d(mesh),
                GpuInstances::indirect_at(&draw, &b.count, offset),
                Transform::IDENTITY,
                Name::new(format!("prism_particles: {} (draw)", spec.name)),
            ))
            .id();
        let info = RenderInfo {
            shape: render.shape,
            stretch: render.stretch,
            attrs: extras_mode == 3,
            frame_role: desc.has_role(Role::Frame),
        };
        commands.queue(move |world: &mut World| {
            let material = (render.install)(world, &DrawBuffers { draw, extras }, &info);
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
    /// Per-view culling of the instances' bounds (the type declares bounds).
    pub cull: bool,
    pub parent: Option<ParentLink>,
}

/// Queues one frame of the type `b` of module `M`: begin, update, spawns, children's spawns
/// (recorded later), and the draw stages (see the [module](self)). Each stage is **one dispatch
/// for the whole type**.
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
    let n_slots = step.n_rows * step.stride;
    let sorted = matches!(b.chain, Chain::View { sorted: true });
    if let Some(job) = b.view_job {
        let view = ParticleViewSettings::new(
            step.stride,
            n_slots,
            u32::from(step.cull),
            u32::from(sorted),
        );
        // A job's settings are written (and so re-extracted) only when they changed.
        if let Ok(mut k) = jobs.collide.get_mut(job) {
            let s = collide_settings(&step.collision, step.dt, view);
            if k.settings != s {
                k.settings = s;
            }
        } else if let Ok(mut k) = jobs.keys.get_mut(job)
            && k.settings != view
        {
            k.settings = view;
        }
    }
    let mut frame = ParticleFrame::default();
    frame.frame = step.frame;
    frame.phase = 2;
    frame.n_spawn = step.n_spawn;
    frame.n_requests = step.n_requests;
    frame.n_slots = n_slots;
    frame.stride = step.stride;
    frame.cap = step.cap;
    frame.seed = step.seed;
    frame.flags = u32::from(b.has_children);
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
        tris: b.surface.clone(),
        params,
        frame,
        _m: PhantomData,
    };
    let key = step.key;
    let st = GpuStage::FrameStart;
    {
        let k = ParticleBegin {
            counters: b.counters.clone(),
            count: b.count.clone(),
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
        recipes.update.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(k).threads(n_slots).stage(st);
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
    let job_dispatches = u32::from(b.view_job.is_some());
    recipes.post.push((
        key,
        Box::new(move |gpu| post(gpu, &b2, n_slots, stats)),
        job_dispatches,
    ));
}

/// The draw stages: live → (order) → draw records.
fn post(gpu: &mut GpuCommands, b: &ParticleBuffers, n_slots: u32, stats: bool) {
    let mut settings = b.settings;
    settings.n_slots = n_slots;
    match b.chain {
        Chain::Build => {
            // One dispatch: every live slot appends its draw record.
            let build = ParticleBuild {
                particles: b.particles.clone(),
                looks: b.looks.clone(),
                instances: b.instances.clone(),
                count: b.count.clone(),
                draw: b.draw.clone(),
                extras: b.extras.clone(),
                settings,
            };
            gpu.dispatch(build)
                .threads(n_slots)
                .stage(GpuStage::FrameStart);
            if stats {
                let alive = ParticleAlive {
                    count: b.count.clone(),
                    counters: b.counters.clone(),
                    settings,
                };
                gpu.dispatch(alive).threads(1).stage(GpuStage::FrameStart);
            }
        }
        Chain::View { sorted } => {
            // Per camera, after the keys (or collision) job of the camera appended the live
            // slots: pad, publish the count and the arguments, sort, gather.
            let st = GpuStage::AfterPrepass;
            let finish = ParticleFinish {
                keys: b.keys.clone(),
                vals: b.vals.clone(),
                count: b.count.clone(),
                args: args_u32(&b.args),
                counters: b.counters.clone(),
                settings: ParticleFinishSettings::new(u32::from(sorted), u32::from(stats), 256),
            };
            // After the camera's keys (or collision) job, which wrote the same buffers.
            let mut d = gpu.dispatch(finish);
            if let Some(label) = &b.view_label {
                d = d.after(label.clone());
            }
            if sorted {
                d.per_element(&b.keys).stage(st).per_camera();
                if let Some(scratch) = &b.scratch {
                    gpu.run(RadixSort::new(&b.keys, scratch).values(&b.vals))
                        .stage(st)
                        .per_camera();
                }
            } else {
                d.threads(1).stage(st).per_camera();
            }
            let mut settings = settings;
            settings.stats = u32::from(stats && sorted);
            let gather = ParticleGather {
                particles: b.particles.clone(),
                looks: b.looks.clone(),
                vals: b.vals.clone(),
                count: b.count.clone(),
                draw: b.draw.clone(),
                extras: b.extras.clone(),
                keys: b.keys.clone(),
                counters: b.counters.clone(),
                settings,
            };
            gpu.dispatch(gather)
                .indirect(&b.args, 0)
                .stage(st)
                .per_camera();
        }
        Chain::Ribbon => {
            let st = GpuStage::FrameStart;
            let collect = ParticleRibbonCollect {
                particles: b.particles.clone(),
                looks: b.looks.clone(),
                instances: b.instances.clone(),
                count: b.count.clone(),
                keys: b.keys.clone(),
                vals: b.vals.clone(),
                settings,
            };
            gpu.dispatch(collect).threads(n_slots).stage(st);
            let finish = ParticleFinish {
                keys: b.keys.clone(),
                vals: b.vals.clone(),
                count: b.count.clone(),
                args: args_u32(&b.args),
                counters: b.counters.clone(),
                settings: ParticleFinishSettings::new(1, u32::from(stats), 256),
            };
            gpu.dispatch(finish).per_element(&b.keys).stage(st);
            if let Some(scratch) = &b.scratch {
                // Stable LSD: by order first, then by ribbon.
                gpu.run(RadixSort::new(&b.keys, scratch).values(&b.vals))
                    .stage(st);
                let rekey = ParticleRibbonRekey {
                    looks: b.looks.clone(),
                    vals: b.vals.clone(),
                    keys: b.keys.clone(),
                    count: b.count.clone(),
                    settings,
                };
                gpu.dispatch(rekey).per_element(&b.keys).stage(st);
                gpu.run(RadixSort::new(&b.keys, scratch).values(&b.vals))
                    .stage(st);
            }
            let gather = ParticleGather {
                particles: b.particles.clone(),
                looks: b.looks.clone(),
                vals: b.vals.clone(),
                count: b.count.clone(),
                draw: b.draw.clone(),
                extras: b.extras.clone(),
                keys: b.keys.clone(),
                counters: b.counters.clone(),
                settings,
            };
            gpu.dispatch(gather).indirect(&b.args, 0).stage(st);
        }
    }
}

/// The indirect dispatch arguments, written as `u32`s by the finish kernel.
fn args_u32(args: &GpuBuffer<DispatchIndirectArgs>) -> GpuBuffer<u32> {
    GpuBuffer::from_handle(args.handle().clone())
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
    for list in [&mut r.begin, &mut r.update, &mut r.spawn, &mut r.events] {
        for (key, f) in list.drain(..) {
            let before = gpu.pending();
            f(&mut gpu);
            diag.add_dispatches(key, gpu.pending().saturating_sub(before) as u32);
        }
    }
    for (key, f, job) in r.post.drain(..) {
        let before = gpu.pending();
        f(&mut gpu);
        diag.add_dispatches(key, gpu.pending().saturating_sub(before) as u32 + job);
    }
}
