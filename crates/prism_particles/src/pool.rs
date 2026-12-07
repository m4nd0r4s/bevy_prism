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
//! | `Build` | unsorted, no collision | **1**: the build kernel compacts the live slots and writes their draw records at once. With bounds and more than one camera: per camera, a clear, the build (culling the view's instances) and, with stats, the count |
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
    ParticleAlive, ParticleBegin, ParticleBoundsClear, ParticleBoundsReduce, ParticleBuild,
    ParticleBuildView, ParticleClearHits, ParticleClearWork, ParticleCollideKernel,
    ParticleEventArgs, ParticleFinish, ParticleGather, ParticleGridClear, ParticleGridCount,
    ParticleGridPrep, ParticleGridScatter, ParticleGridSort, ParticleKeys, ParticleRibbonCollect,
    ParticleRibbonRekey, ParticleSim, ParticleWorldPass, event_codec,
};
use crate::layout::{ParticleLayout, Role};
use crate::module::{ParticleCollide, ParticleModule};
use crate::render::{DrawBuffers, ParticleRender, ParticleShape, RenderInfo};
use crate::types::{
    DeathEvent, GRID_ITEM_WORDS, ParticleBeginSettings, ParticleCollideSettings, ParticleCore,
    ParticleEventSettings, ParticleFinishSettings, ParticleFrame, ParticleGatherSettings,
    ParticleGridSettings, ParticleInstance, ParticleViewSettings, ParticleWorld, SpawnRequest,
    counters as c, frame_flags,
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

/// The response of an emitter type to a collision, with the scene depth
/// (`collide = Depth`) and with the analytic colliders (`collide = Colliders`).
///
/// `bounce`, `friction`, `kill`, `stick` and `event_speed` apply to both sources; `thickness` and
/// `floor` are the depth's; `radius` is the colliders'.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleCollision {
    /// Fraction of the normal velocity returned on bounce.
    pub bounce: f32,
    /// Fraction of the tangential velocity lost on bounce.
    pub friction: f32,
    /// Minimum thickness (m) behind the surface that still counts as "just passed through"
    /// (depth).
    pub thickness: f32,
    /// Scene floor height (depth): a particle below it where the depth sees nothing (off screen,
    /// behind an object) dies, and the `tunnel` counter counts the ones that ended up below the
    /// visible floor.
    pub floor: Option<f32>,
    /// The particle dies on its first collision (after the `on_collide` hook and the collision
    /// event; the `on_death` hook and the death event follow).
    pub kill: bool,
    /// The particle stops dead on a collision (no bounce).
    pub stick: bool,
    /// Collisions slower than this (m/s, along the normal) are resting contacts: the particle is
    /// pushed out, but no `on_collide` hook, typed event or `Spawn::on_collision_of` spawn
    /// happens. It keeps a particle at rest on a floor from raising an event every frame.
    pub event_speed: f32,
    /// The particle's radius (m) for the analytic colliders (the surface is inflated by it).
    pub radius: f32,
}

impl Default for ParticleCollision {
    fn default() -> Self {
        Self {
            bounce: 0.35,
            friction: 0.15,
            thickness: 0.3,
            floor: None,
            kill: false,
            stick: false,
            event_speed: 0.5,
            radius: 0.0,
        }
    }
}

impl ParticleCollision {
    /// Dies on the first collision.
    pub fn killing() -> Self {
        Self {
            kill: true,
            ..Self::default()
        }
    }

    /// Stops dead on the first collision.
    pub fn sticking() -> Self {
        Self {
            stick: true,
            ..Self::default()
        }
    }

    /// The `frame_flags` bits of the response (`KILL`, `STICK`).
    pub(crate) fn flags(&self) -> u32 {
        use crate::types::frame_flags::{KILL, STICK};
        (if self.kill { KILL } else { 0 }) | (if self.stick { STICK } else { 0 })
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
    /// The type measures its instances' bounds on the GPU ([`crate::Bounds::Gpu`]).
    pub gpu_bounds: bool,
    /// Typed events the ring holds (the emitter's override of the module's `capacity`).
    pub event_capacity: u32,
    /// Cell size (m) of the neighbours grid (the emitter's override of the module's radius).
    pub grid_cell: f32,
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

/// The buffers and geometry of a type's neighbours grid. The sorted items and the cell starts the
/// simulation reads live in the `dead` buffer, after the free lists (one `u32` buffer, one binding).
#[derive(Clone)]
struct GridBuffers {
    /// `cells + 1` counts, then the scan's input.
    counts: GpuBuffer<u32>,
    /// The scan's output: the start of each cell's range.
    starts: GpuBuffer<u32>,
    /// A copy of the starts the scatter advances.
    cursor: GpuBuffer<u32>,
    cells: u32,
    dim: u32,
    cell: f32,
    /// `NeighborPlane::code` of the module's grid.
    plane: u32,
    /// Word offsets in `dead`.
    items: u32,
    starts_offset: u32,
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
    /// Collision events for `Spawn::on_collision_of` children (a one-element dummy before there is
    /// one).
    hits: GpuBuffer<DeathEvent>,
    hit_capacity: u32,
    has_hit_children: bool,
    /// The hit buffer also feeds the module's `on_collide` hook for the scene-depth collisions.
    hook_hits: bool,
    /// The ring of typed events (a one-element dummy without `events(..)`): records of
    /// `ring_words` words, `ring_capacity` of them.
    ring: GpuBuffer<u32>,
    ring_capacity: u32,
    ring_words: u32,
    /// The neighbours grid (a module with `neighbors(..)`).
    grid: Option<GridBuffers>,
    /// `Bounds::Gpu`: 8 words per instance row (see `bounds_reduce.wesl`).
    bounds: Option<GpuBuffer<u32>>,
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
    /// An unsorted type with bounds: the per-camera build job (paused while one build serves
    /// every camera) and its graph label.
    build_job: Option<Entity>,
    build_label: Option<String>,
    draw_entity: Option<Entity>,
    /// The NaN check's and the picker's buffers (empty without the `debug` feature).
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    pub(crate) debug: crate::debug::DebugBuffers,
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
    /// The cold buffer as `vec4`s (the debug passes read it by word).
    #[allow(dead_code)]
    pub(crate) fn looks_vec4(&self) -> &GpuBuffer<Vec4> {
        &self.looks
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
    /// The typed-event ring (words; see [`crate::module::ParticleInfo::has_event`]) and its geometry:
    /// capacity in records and words per record.
    pub fn event_ring(&self) -> (&GpuBuffer<u32>, u32, u32) {
        (&self.ring, self.ring_capacity, self.ring_words)
    }
    /// Is the type a parent of `on_collision_of` children (does it record collision events)?
    pub fn has_hit_children(&self) -> bool {
        self.has_hit_children
    }
    pub(crate) fn hits_buffer(&self) -> &GpuBuffer<DeathEvent> {
        &self.hits
    }
    /// Capacity of the collision-event buffer (0 until the type has such a child).
    pub fn hit_capacity(&self) -> u32 {
        if self.has_hit_children || self.hook_hits {
            self.hit_capacity
        } else {
            0
        }
    }
    /// The measured bounds of each instance row (`Bounds::Gpu`): 8 words per row, `[min xyz,
    /// max xyz]` as ordered integers, the top speed's bits and the live count. The CPU decodes
    /// them (`decode_bounds`); `None` for a type with other bounds.
    pub fn bounds(&self) -> Option<&GpuBuffer<u32>> {
        self.bounds.as_ref()
    }
    /// The neighbours grid's geometry `(cell size, cells per axis)`, if the type has one.
    pub fn grid(&self) -> Option<(f32, u32)> {
        self.grid.as_ref().map(|g| (g.cell, g.dim))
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
    /// The neighbours grids, built from last frame's positions before the update.
    grid: Vec<(EmitterType, Recipe)>,
    update: Vec<(EmitterType, Recipe)>,
    /// The depth collisions of the previous frame, for the `on_collide` hook (before the world pass).
    depth_hits: Vec<(EmitterType, Recipe)>,
    /// The world pass: analytic colliders and the hooks, after the update and before the spawns.
    world: Vec<(EmitterType, Recipe)>,
    spawn: Vec<(EmitterType, Recipe)>,
    events: Vec<(EmitterType, Recipe)>,
    /// After the children consumed the collision events: empties the hit buffers.
    cleanup: Vec<(EmitterType, Recipe)>,
    /// `Bounds::Gpu`: the measurement of the frame's final particles.
    bounds: Vec<(EmitterType, Recipe)>,
    /// The NaN check and the picker, after everything that writes particles and before the draw.
    debug: Vec<(EmitterType, Recipe)>,
    /// The draw stages, with the dispatches the type's per-camera job adds (1 with one).
    post: Vec<(EmitterType, Recipe, u32)>,
}

impl ParticleRecipes {
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    pub(crate) fn push_debug(&mut self, key: EmitterType, recipe: Recipe) {
        self.debug.push((key, recipe));
    }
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
    commands: Commands<'w, 's>,
    collide: Query<'w, 's, &'static mut ParticleCollideKernel>,
    keys: Query<'w, 's, &'static mut ParticleKeys>,
    build: Query<'w, 's, &'static mut ParticleBuildView>,
    dispatch: Query<'w, 's, &'static mut Dispatch>,
    paused: Query<'w, 's, (), With<Paused>>,
}

impl ParticleJobs<'_, '_> {
    /// Gives a type's draw entity the layers its instances are on.
    pub(crate) fn set_layers(
        &mut self,
        draw: Entity,
        layers: bevy::camera::visibility::RenderLayers,
    ) {
        self.commands.entity(draw).try_insert(layers);
    }

    /// A job covers the slots in use, not the whole buffer (written only when it changed).
    fn cover(&mut self, job: Entity, n_slots: u32) {
        if let Ok(mut d) = self.dispatch.get_mut(job) {
            let want = Dispatch::threads(n_slots);
            if *d != want {
                *d = want;
            }
        }
    }
}

fn collide_settings(
    s: &ParticleCollision,
    dt: f32,
    view: ParticleViewSettings,
    enabled: bool,
    hit_capacity: u32,
    cold: u32,
) -> ParticleCollideSettings {
    let mut v = ParticleCollideSettings::default();
    v.enabled = u32::from(enabled);
    v.flags = s.flags();
    v.hit_capacity = hit_capacity;
    v.event_speed = s.event_speed;
    v.cold = cold;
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
    // The neighbours grid lives after the free lists in the same buffer: the cells' starts and the
    // sorted items (see `GridBuffers`).
    let grid = info.neighbors.map(|nb| {
        let dim = nb.dim;
        let cells = nb.plane.cells(dim);
        GridBuffers {
            counts: gpu.buffer_uninit(u64::from(cells) + 1),
            starts: gpu.buffer_uninit(u64::from(cells) + 1),
            cursor: gpu.buffer_uninit(u64::from(cells) + 1),
            cells,
            dim,
            plane: nb.plane.code(),
            cell: if spec.grid_cell > 0.0 {
                spec.grid_cell
            } else {
                nb.radius
            },
            items: slots,
            starts_offset: slots + slots * GRID_ITEM_WORDS,
        }
    });
    let dead_words = match &grid {
        Some(g) => u64::from(g.starts_offset) + u64::from(g.cells) + 1,
        None => n,
    };
    let (ring_capacity, ring_words) = if info.has_event {
        let codec = event_codec::<M::Event>()
            .unwrap_or_else(|e| panic!("module `{}`: event type: {e}", M::NAME));
        (spec.event_capacity.max(1), codec.words)
    } else {
        (0, 0)
    };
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
        0,
    );
    let mut b = ParticleBuffers {
        slots,
        stride: spec.stride,
        rows,
        particles: gpu.buffer_uninit(n), // zeroed by wgpu: life = 0 → all dead
        looks: GpuBuffer::from_handle(cold.handle().clone()),
        cold_stride: (cold_size / 16) as u32,
        dead: gpu.buffer_uninit(dead_words),
        counters: gpu.buffer_uninit(c::len(rows as usize) as u64),
        instances: gpu.buffer(table),
        requests: gpu.buffer(vec![SpawnRequest::default(); requests_len.max(1) as usize]),
        surface: gpu.buffer(crate::mesh_surface::combined_table(&vec![
            None;
            M::mesh_samplers()
                .len()
                .max(1)
        ])),
        events: gpu.buffer(vec![DeathEvent::default()]),
        event_capacity: 0,
        dummy_events: gpu.buffer(vec![DeathEvent::default()]),
        hits: gpu.buffer(vec![DeathEvent::default()]),
        hit_capacity: 0,
        has_hit_children: false,
        hook_hits: false,
        ring: if ring_capacity > 0 {
            gpu.buffer(vec![0u32; 1 + (ring_capacity * ring_words) as usize])
        } else {
            gpu.buffer(vec![0u32])
        },
        ring_capacity,
        ring_words,
        grid,
        bounds: spec
            .gpu_bounds
            .then(|| gpu.buffer_uninit(u64::from(rows) * 8)),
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
        build_job: None,
        build_label: None,
        draw_entity: None,
        debug: crate::debug::DebugBuffers::new(
            gpu,
            &desc,
            (cold_size / 16) as u32,
            crate::debug::PickFootprint::of(
                spec.render.as_ref(),
                &desc.attributes(),
                mesh_bounding_radius(spec.render.as_ref(), meshes),
            ),
        ),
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
                        hits: b.hits.clone(),
                        looks: b.looks.clone(),
                        settings: collide_settings(
                            &spec.collision,
                            0.0,
                            view,
                            true,
                            0,
                            b.cold_stride,
                        ),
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
    if chain == Chain::Build && spec.cull {
        // The per-camera build (several cameras see the type): an entity job, as the view kernels
        // need a view; paused while a single global build serves every camera.
        let label = format!("prism_particles: {} (view build)", spec.name);
        let mut settings = b.settings;
        settings.cull = 1;
        let job = commands
            .spawn((
                ParticleBuildView {
                    particles: b.particles.clone(),
                    looks: b.looks.clone(),
                    instances: b.instances.clone(),
                    count: b.count.clone(),
                    draw: b.draw.clone(),
                    extras: b.extras.clone(),
                    settings,
                    view: ViewBinding,
                },
                Dispatch::per_element(&b.particles),
                GpuStage::AfterPrepass,
                GpuLabel::new(label.clone()),
                Paused,
                Name::new(format!("prism_particles: {} (view build)", spec.name)),
            ))
            .id();
        b.build_job = Some(job);
        b.build_label = Some(label);
        owned.push(job);
    }
    if let Some(render) = spec.render.clone() {
        let mesh = match (&render.merged, &render.mesh) {
            (Some(sources), _) => {
                // Several meshes in one: a placeholder now, merged when the sources are loaded.
                let target = meshes.add(crate::mesh_merge::placeholder());
                let (t, s) = (target.clone(), sources.clone());
                commands.queue(move |world: &mut World| {
                    world
                        .get_resource_or_init::<crate::mesh_merge::MeshMerges>()
                        .add(t, s);
                });
                target
            }
            (None, Some(mesh)) => mesh.clone(),
            (None, None) => meshes.add(Rectangle::new(1.0, 1.0)),
        };
        let draw = b.draw.clone();
        let extras = b.extras.clone();
        // An unsorted type draws the work cell, a type with a finish kernel the final one.
        let offset = if compacts { 4 } else { 0 };
        let id = commands
            .spawn((
                Mesh3d(mesh),
                GpuInstances::indirect_at(&draw, &b.count, offset),
                ParticleDraw,
                Transform::IDENTITY,
                Name::new(format!("prism_particles: {} (draw)", spec.name)),
            ))
            .id();
        let info = RenderInfo {
            shape: render.shape,
            stretch: render.stretch,
            attrs: extras_mode == 3,
            frame_role: desc.has_role(Role::Frame),
            mesh_groups: render.merged.is_some(),
            ribbon_flat: render.flat,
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

/// Radius of the sphere around its origin that holds a renderer's mesh (m at size 1): the farthest
/// corner of its box. A mesh that is not loaded yet, a merged one and the default quad are a
/// guess of 0.75 (a unit cube's half diagonal is 0.87).
fn mesh_bounding_radius(
    render: Option<&crate::render::ParticleRender>,
    meshes: &Assets<Mesh>,
) -> f32 {
    use bevy::mesh::VertexAttributeValues;
    let Some(r) = render else { return 0.5 };
    if r.merged.is_some() {
        return 0.75;
    }
    let Some(mesh) = r.mesh.as_ref().and_then(|h| meshes.get(h)) else {
        return 0.75;
    };
    let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return 0.75;
    };
    pos.iter()
        .map(|p| Vec3::from(*p).length())
        .fold(0.0, f32::max)
        .max(1e-3)
}

/// Marks the entity that draws a type's particles (the one the renderer's material is on), so
/// tools can tell a particle draw from any other mesh (the inspector's "particles only" view).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct ParticleDraw;

/// Which events a sub-emitter child reacts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// A death of the parent's particles (`Spawn::on_death_of`).
    Death,
    /// A collision of the parent's particles (`Spawn::on_collision_of`).
    Collision,
}

/// A type with `on_death_of` children writes death events: gives it an event buffer with one
/// slot per particle. Idempotent.
pub(crate) fn link_parent(gpu: &mut GpuAssets, parent: &mut ParticleBuffers) {
    if !parent.has_children {
        parent.has_children = true;
        parent.event_capacity = parent.slots;
        parent.events = gpu.buffer_uninit(u64::from(parent.slots));
    }
}

/// A type with `on_collision_of` children writes collision events: gives it a hit buffer of
/// `capacity` events (`slots` at most). Idempotent.
pub(crate) fn link_hit_parent(gpu: &mut GpuAssets, parent: &mut ParticleBuffers, capacity: u32) {
    if !parent.has_hit_children {
        parent.has_hit_children = true;
        give_hits(gpu, parent, capacity);
    }
}

/// A type whose module has an `on_collide` hook and collides with the scene depth records its
/// depth collisions in the hit buffer, for the hook to run over in the next frame. Idempotent
/// (the buffer is shared with `on_collision_of` children).
pub(crate) fn link_hook_hits(gpu: &mut GpuAssets, buffers: &mut ParticleBuffers, capacity: u32) {
    if !buffers.hook_hits {
        buffers.hook_hits = true;
        give_hits(gpu, buffers, capacity);
    }
}

fn give_hits(gpu: &mut GpuAssets, b: &mut ParticleBuffers, capacity: u32) {
    if b.hit_capacity == 0 {
        b.hit_capacity = capacity.clamp(1, b.slots);
        b.hits = gpu.buffer_uninit(u64::from(b.hit_capacity));
    }
}

/// A type's parent, as its child's recording needs it.
#[derive(Clone)]
pub(crate) struct ParentLink {
    /// Events per parent event.
    pub per_event: u32,
    /// Which of the parent instance's `children` the child's rows are.
    pub slot: u32,
    pub kind: EventKind,
    pub counters: GpuBuffer<u32>,
    /// The parent's death or hit buffer, by `kind`.
    pub events: GpuBuffer<DeathEvent>,
    pub event_capacity: u32,
}

/// One frame of a type, as its arena describes it.
#[derive(Clone)]
pub(crate) struct TypeStep {
    pub key: EmitterType,
    /// The images of the module's `#[texture]` fields.
    pub textures: Vec<AssetId<Image>>,
    /// The type's per-instance `#[param]` binds.
    pub param_binds: Vec<(String, u32, u32)>,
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
    /// Cameras that can see the type's draw entity this frame.
    pub views: u32,
    pub parent: Option<ParentLink>,
    /// `FrameCount` of the main world frame.
    pub main_frame: u32,
    /// The neighbours grid sorts each cell's items (`Emitter::ordered_neighbors`).
    pub grid_ordered: bool,
    /// The emitter's collider and force-field layers.
    pub collide_mask: u32,
    pub field_mask: u32,
    /// The emitter collides with the scene depth / the analytic colliders.
    pub depth_on: bool,
    pub colliders_on: bool,
    /// The emitter's typed events are on.
    pub events_on: bool,
    /// The frame's colliders and force fields.
    pub world: ParticleWorld,
    /// The NaN check and the picker (the `debug` feature).
    pub debug: crate::debug::DebugStep,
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
    let info = M::info();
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
            let s = collide_settings(
                &step.collision,
                step.dt,
                view,
                step.depth_on,
                b.hit_capacity(),
                b.cold_stride,
            );
            if k.settings != s {
                k.settings = s;
            }
            if (b.has_hit_children || b.hook_hits) && k.hits.id() != b.hits.id() {
                k.hits = b.hits.clone();
            }
        } else if let Ok(mut k) = jobs.keys.get_mut(job)
            && k.settings != view
        {
            k.settings = view;
        }
        jobs.cover(job, n_slots);
    }
    // The per-camera build of an unsorted type: runs (once per camera) only while several
    // cameras see the type, and covers the slots in use.
    let per_view = b.chain == Chain::Build && step.cull && step.views >= 2;
    if let Some(job) = b.build_job {
        if per_view {
            if let Ok(mut k) = jobs.build.get_mut(job) {
                let mut settings = b.settings;
                settings.n_slots = n_slots;
                settings.cull = 1;
                if k.settings != settings {
                    k.settings = settings;
                }
            }
            jobs.cover(job, n_slots);
            if jobs.paused.contains(job) {
                jobs.commands.entity(job).remove::<Paused>();
            }
        } else if !jobs.paused.contains(job) {
            jobs.commands.entity(job).insert(Paused);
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
    frame.flags = (if b.has_children {
        frame_flags::DEATH_EVENTS
    } else {
        0
    }) | (if b.has_hit_children {
        frame_flags::HIT_EVENTS
    } else {
        0
    }) | step.collision.flags()
        | (if step.events_on && info.has_event {
            frame_flags::EVENTS_ON
        } else {
            0
        })
        | (if step.colliders_on && info.colliders {
            frame_flags::COLLIDERS_ON
        } else {
            0
        });
    frame.main_frame = step.main_frame;
    frame.collide_mask = step.collide_mask;
    frame.field_mask = step.field_mask;
    frame.hit_capacity = b.hit_capacity();
    frame.bounce = step.collision.bounce;
    frame.friction = step.collision.friction;
    frame.event_speed = step.collision.event_speed;
    frame.radius = step.collision.radius;
    for (name, offset, comps) in &step.param_binds {
        let bindable = M::bindable_params();
        if let Some(i) = bindable.iter().position(|(n, c)| n == name && c == comps) {
            frame.binds[i] = UVec4::new(*offset, *comps, 0, 0);
        }
    }
    frame.ring_capacity = b.ring_capacity;
    frame.ring_words = b.ring_words;
    if let Some(g) = &b.grid {
        frame.grid_cell = g.cell;
        frame.grid_dim = g.dim;
        frame.grid_items = g.items;
        frame.grid_starts = g.starts_offset;
        frame.grid_plane = g.plane;
    }
    let events = if b.has_children {
        b.events.clone()
    } else {
        b.dummy_events.clone()
    };
    let hits = if b.has_hit_children || b.hook_hits {
        b.hits.clone()
    } else {
        b.dummy_events.clone()
    };
    let sim = ParticleSim::<M> {
        particles: b.particles.clone(),
        looks: b.looks_as::<M::Layout>(),
        dead: b.dead.clone(),
        counters: b.counters.clone(),
        instances: b.instances.clone(),
        events: events.clone(),
        requests: b.requests.clone(),
        tris: b.surface.clone(),
        params,
        frame,
        world: step.world,
        textures: step.textures.clone(),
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
    if let Some(g) = b.grid.clone() {
        let settings = ParticleGridSettings::new(
            g.cells,
            g.dim,
            g.cell,
            n_slots,
            step.stride,
            g.items,
            g.starts_offset,
            g.plane,
        );
        let ordered = step.grid_ordered;
        let (particles, instances, dead) =
            (b.particles.clone(), b.instances.clone(), b.dead.clone());
        recipes.grid.push((
            key,
            Box::new(move |gpu| {
                let cells = g.cells + 1;
                gpu.dispatch(ParticleGridClear {
                    counts: g.counts.clone(),
                    settings,
                })
                .threads(cells)
                .stage(st);
                gpu.dispatch(ParticleGridCount {
                    particles: particles.clone(),
                    instances: instances.clone(),
                    counts: g.counts.clone(),
                    settings,
                })
                .threads(n_slots)
                .stage(st);
                gpu.run(prism_std::scan::ExclusiveSum::new(&g.counts, &g.starts))
                    .stage(st);
                gpu.dispatch(ParticleGridPrep {
                    starts: g.starts.clone(),
                    cursor: g.cursor.clone(),
                    dead: dead.clone(),
                    settings,
                })
                .threads(cells)
                .stage(st);
                gpu.dispatch(ParticleGridScatter {
                    particles,
                    instances,
                    cursor: g.cursor.clone(),
                    dead: dead.clone(),
                    settings,
                })
                .threads(n_slots)
                .stage(st);
                if ordered {
                    // Each cell's items by slot: the walk is the same every frame and every run.
                    gpu.dispatch(ParticleGridSort { dead, settings })
                        .threads(g.cells)
                        .stage(st);
                }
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
    if info.on_collide && info.collide == ParticleCollide::Depth && step.depth_on && b.hook_hits {
        // The `on_collide` hook for last frame's depth collisions: one thread per recorded event,
        // before anything of this frame appends to the list; a type with no `on_collision_of`
        // child empties it right after (the children's cleanup does it otherwise).
        let mut k = ParticleWorldPass::<M> {
            particles: b.particles.clone(),
            looks: b.looks_as::<M::Layout>(),
            dead: b.dead.clone(),
            counters: b.counters.clone(),
            instances: b.instances.clone(),
            events: events.clone(),
            hits: hits.clone(),
            ring: b.ring.clone(),
            params,
            frame,
            world: step.world,
            textures: step.textures.clone(),
            _m: PhantomData,
        };
        k.frame.phase = 4;
        let threads = b.hit_capacity;
        let clear = (!b.has_hit_children).then(|| ParticleClearHits {
            counters: b.counters.clone(),
        });
        recipes.depth_hits.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(k).threads(threads).stage(st);
                if let Some(c) = clear {
                    gpu.dispatch(c).threads(1).stage(st);
                }
            }),
        ));
    }
    if info.needs_world_pass() {
        let k = ParticleWorldPass::<M> {
            particles: b.particles.clone(),
            looks: b.looks_as::<M::Layout>(),
            dead: b.dead.clone(),
            counters: b.counters.clone(),
            instances: b.instances.clone(),
            events,
            hits,
            ring: b.ring.clone(),
            params,
            frame,
            world: step.world,
            textures: step.textures.clone(),
            _m: PhantomData,
        };
        recipes.world.push((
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
        let count_index = match p.kind {
            EventKind::Death => c::EVENTS,
            EventKind::Collision => c::HITS,
        } as u32;
        let ea = ParticleEventArgs {
            counters: b.counters.clone(),
            parent_counters: p.counters.clone(),
            args: args.clone(),
            settings: ParticleEventSettings::new(p.event_capacity, count_index),
        };
        recipes.events.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(ea).threads(1).stage(st);
                gpu.dispatch(k).indirect(&args, 0).stage(st);
            }),
        ));
    }
    if b.has_hit_children {
        let k = ParticleClearHits {
            counters: b.counters.clone(),
        };
        recipes.cleanup.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(k).threads(1).stage(st);
            }),
        ));
    }
    if let Some(bounds) = b.bounds.clone() {
        let (particles, instances) = (b.particles.clone(), b.instances.clone());
        let (rows, stride) = (step.n_rows, step.stride);
        recipes.bounds.push((
            key,
            Box::new(move |gpu| {
                gpu.dispatch(ParticleBoundsClear {
                    bounds: bounds.clone(),
                    settings: ParticleBeginSettings::new(rows),
                })
                .threads(rows)
                .stage(st);
                gpu.dispatch(ParticleBoundsReduce {
                    particles,
                    instances,
                    bounds,
                    settings: ParticleViewSettings::new(stride, n_slots, 0, 0),
                })
                .threads(n_slots)
                .stage(st);
            }),
        ));
    }
    crate::debug::queue(recipes, b, key, n_slots, &step.debug);
    let b2 = b.clone();
    let stats = step.stats;
    // (`per_view`, above: one build for all the cameras would have to keep what any of them sees.)
    let job_dispatches = u32::from(b.view_job.is_some() || (per_view && b.build_job.is_some()));
    recipes.post.push((
        key,
        Box::new(move |gpu| post(gpu, &b2, n_slots, stats, per_view)),
        job_dispatches,
    ));
}

/// The draw stages: live → (order) → draw records.
fn post(gpu: &mut GpuCommands, b: &ParticleBuffers, n_slots: u32, stats: bool, per_view: bool) {
    let mut settings = b.settings;
    settings.n_slots = n_slots;
    match b.chain {
        Chain::Build if per_view => {
            // Per camera, just before its own main pass: clear the list, then the camera's build
            // job (see `create_buffers`) appends to it with the view's culling, then the count.
            let st = GpuStage::AfterPrepass;
            let mut d = gpu.dispatch(ParticleClearWork {
                count: b.count.clone(),
            });
            if let Some(label) = &b.build_label {
                d = d.before(label.clone());
            }
            d.threads(1).stage(st).per_camera();
            if stats {
                let alive = ParticleAlive {
                    count: b.count.clone(),
                    counters: b.counters.clone(),
                    settings,
                };
                let mut d = gpu.dispatch(alive);
                if let Some(label) = &b.build_label {
                    d = d.after(label.clone());
                }
                d.threads(1).stage(st).per_camera();
            }
        }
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
                count: b.count.clone(),
                args: args_u32(&b.args),
                counters: b.counters.clone(),
                settings: ParticleFinishSettings::new(u32::from(stats), 256),
            };
            // After the camera's keys (or collision) job, which wrote the same buffers.
            let mut d = gpu.dispatch(finish);
            if let Some(label) = &b.view_label {
                d = d.after(label.clone());
            }
            d.threads(1).stage(st).per_camera();
            if sorted && let Some(scratch) = &b.scratch {
                // Over the first `count` keys: the cost follows the live particles, not the budget.
                gpu.run(
                    RadixSort::new(&b.keys, scratch)
                        .values(&b.vals)
                        .count(&b.count, 0),
                )
                .stage(st)
                .per_camera();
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
                count: b.count.clone(),
                args: args_u32(&b.args),
                counters: b.counters.clone(),
                settings: ParticleFinishSettings::new(u32::from(stats), 256),
            };
            gpu.dispatch(finish).threads(1).stage(st);
            if let Some(scratch) = &b.scratch {
                // Stable LSD: by order first, then by ribbon; both over the first `count` keys.
                gpu.run(
                    RadixSort::new(&b.keys, scratch)
                        .values(&b.vals)
                        .count(&b.count, 0),
                )
                .stage(st);
                let rekey = ParticleRibbonRekey {
                    looks: b.looks.clone(),
                    vals: b.vals.clone(),
                    keys: b.keys.clone(),
                    count: b.count.clone(),
                    settings,
                };
                gpu.dispatch(rekey).indirect(&b.args, 0).stage(st);
                gpu.run(
                    RadixSort::new(&b.keys, scratch)
                        .values(&b.vals)
                        .count(&b.count, 0),
                )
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

/// Records all phases of all types, in order: begins, neighbours grids, updates, world passes,
/// spawns, events (children read what their parents wrote this frame), the cleanup of the
/// collision events and the rest. Counts the dispatches each type recorded.
fn record(
    mut gpu: GpuCommands,
    mut recipes: ResMut<ParticleRecipes>,
    mut diag: ResMut<crate::arena::ParticleDiagnostics>,
) {
    let r = &mut *recipes;
    diag.begin_frame();
    for list in [
        &mut r.begin,
        &mut r.grid,
        &mut r.update,
        &mut r.depth_hits,
        &mut r.world,
        &mut r.spawn,
        &mut r.events,
        &mut r.cleanup,
        &mut r.bounds,
        &mut r.debug,
    ] {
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
