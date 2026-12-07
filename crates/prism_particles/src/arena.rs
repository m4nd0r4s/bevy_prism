//! Instances, arenas and batching (`docs/vfx-particles-proposal.md` §2.6).
//!
//! Every [`Emitter`] type owns **one arena**: one hot buffer, one cold buffer and one free list,
//! sized to the type's `budget` and cut into **slices** of `stride` slots. An **instance** (one
//! live use of the type: a `VfxPlayer`'s emitter, a `ParticleEffect`, or the slices
//! `VfxCommands::emit` spawns into) holds one slice and one row of the type's **instance table**:
//! its transform, previous transform, parameters, clock and flags. Starting a one-shot is a slice
//! allocation from a free list on the CPU: **no GPU buffer is created**.
//!
//! Every stage (begin, update, spawn, events, compact, sort, gather) is **one dispatch per type**,
//! indexed by (instance, local index), so the dispatch count per frame follows the number of
//! types on screen, not the number of instances.
//!
//! [`ParticleTypes`] is the resource that owns the arenas. Owners (the `VfxPlayer` and
//! `ParticleEffect` systems of `prism_vfx`, or your own) [`start`](ParticleTypes::start) an
//! instance, feed it an [`InstanceInput`] every frame (clock, step, transform, parameters), and
//! read an [`InstanceReport`] back. Gameplay can [`emit`](ParticleTypes::emit) without an
//! instance at all.
//!
//! # A full type is visible
//!
//! When an instance needs a slice and none is free, the emitter's
//! [`BudgetPolicy`] decides (`Skip` the new one, or `Steal` the oldest's
//! slice); spawns that find no free slot inside a slice are dropped by the GPU and counted. All of
//! it shows in [`ParticleDiagnostics`] (`saturated`), and is logged once per episode with the
//! type's name. It never fails silently.

use std::any::TypeId;
use std::collections::{BTreeSet, VecDeque};

use bevy::camera::primitives::{Frustum, Sphere};
use bevy::camera::visibility::RenderLayers;
use bevy::diagnostic::FrameCount;
use bevy::math::Vec3A;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_compute::GpuCommandQueue;
use prism_gpu::BatchMirror;
use prism_gpu::prelude::*;

use crate::emitter::{Bounds, BudgetPolicy, Emitter, EmitterType, Spawn, SpawnKind};
use crate::layout::Role;
use crate::module::ParticleCollide;
use crate::module::ParticleModule;
use crate::pool::{
    BufferSpec, EventKind, ParentLink, ParticleBuffers, ParticleJobs, ParticleRecipes,
    ParticleSystems, TypeStep, create_buffers, link_hit_parent, link_hook_hits, link_parent,
    queue_type, slice_stride,
};
use crate::render::ParticleShape;
use crate::types::{
    ParticleInstance, SpawnRequest, counters as c,
    instance_flags::{ACTIVE, RESET, SKIP, VISIBLE},
};
use crate::world::ParticleWorldState;

/// Most slices (rows of the instance table) an arena can have. A larger `budget / capacity` is
/// clamped to this (and the clamp is logged).
pub const MAX_ROWS: u32 = 4096;

/// How many frames a type stays reported as saturated after the last sign of it.
const SATURATED_FRAMES: u32 = 60;

const NONE: u32 = u32::MAX;

/// A running instance of an emitter type: a row of its arena. Stale (and ignored) once the
/// instance is released or loses its slice to a steal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceId {
    ty: EmitterType,
    row: u32,
    generation: u32,
}

impl InstanceId {
    /// The type the instance belongs to.
    pub fn emitter_type(&self) -> EmitterType {
        self.ty
    }
    /// The instance's row in the type's table (its slice is `row * stride ..`).
    pub fn row(&self) -> u32 {
        self.row
    }
}

/// What an owner tells the arena about an instance, every frame.
#[derive(Clone, Debug)]
pub struct InstanceInput {
    /// The instance's transform (`GlobalTransform`): `SpawnInput.world_from_local`.
    pub world_from_local: Mat4,
    /// The instance's clock (s), advanced by the owner (so pausing, time scale, looping and
    /// seeking are the owner's). `SpawnInput.time` and `UpdateInput.time` read it. A value that
    /// goes **backwards** restarts the spawn schedule (a loop, a restart).
    pub time: f32,
    /// The simulation step this frame (s), already scaled (it may be `0`: `update()` still runs,
    /// with `dt = 0`).
    pub dt: f32,
    /// Paused: nothing is simulated or spawned this frame, and the particles stay where they are
    /// (still drawn).
    pub paused: bool,
    /// May the spawners run? `false` once an instance is stopping or past its duration.
    pub spawning: bool,
    /// Draw the instance's particles? `false` while prewarming.
    pub visible: bool,
    /// Per-instance parameters: `SpawnInput.instance.params` / `UpdateInput.instance.params`.
    pub params: [Vec4; 4],
    /// `SpawnInput.instance.user` (and `emit_user` for spawns of the rate and burst spawners).
    pub user: u32,
    /// The instance's seed.
    pub seed: u32,
    /// Spawns the owner requests, on top of the spawners (a `ParticleEffect`'s rate accumulator).
    /// They **accumulate** until a frame is recorded, so none is lost while the shaders compile.
    pub extra_spawns: u32,
    /// Scales the spawners (rates, per-meter and bursts; not `Spawn::on_death_of`): `1` is the
    /// emitter as defined, `0.25` a quarter of the particles. A burst never rounds down to nothing
    /// while the scale is above zero. It is what a quality setting and a distance LOD turn.
    pub spawn_scale: f32,
    /// The render layers of the owner (its `RenderLayers`, layer 0 without one): a camera draws
    /// the instance's particles only if it renders one of them. The type's draw entity takes the
    /// union of the layers of its visible instances, so instances of one type on different layers
    /// are seen by the cameras of either (a type is one draw).
    pub layers: RenderLayers,
}

impl Default for InstanceInput {
    fn default() -> Self {
        Self {
            world_from_local: Mat4::IDENTITY,
            time: 0.0,
            dt: 0.0,
            paused: false,
            spawning: true,
            visible: true,
            params: [Vec4::ZERO; 4],
            user: 0,
            seed: 0,
            extra_spawns: 0,
            spawn_scale: 1.0,
            layers: RenderLayers::default(),
        }
    }
}

/// Why [`ParticleTypes::start`] did not give an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    /// The type is not defined.
    UnknownType,
    /// Every slice is taken and the policy is [`BudgetPolicy::Skip`] (or there is nothing to
    /// steal). Counted in the diagnostics.
    BudgetFull,
}

/// Why [`ParticleTypes::define`] refused a definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefineError {
    /// A type with that name already exists.
    AlreadyDefined(EmitterType),
    /// The emitter's module type was not registered (`add_particle_module::<M>()` or
    /// `add_vfx_module::<M>()`), so nothing would ever simulate it.
    ModuleNotRegistered(&'static str),
    /// The renderer reads a particle attribute the module's layout does not have.
    MissingRole {
        /// The renderer (`ribbon`, `stretched`).
        renderer: &'static str,
        /// The layout's name.
        layout: &'static str,
        /// The role it needs.
        role: &'static str,
        /// A field that adds it.
        suggestion: &'static str,
    },
    /// The renderer cannot be combined with another setting of the emitter.
    Incompatible {
        /// The renderer.
        renderer: &'static str,
        /// What it cannot be combined with.
        with: &'static str,
    },
    /// The emitter asks for something its module was not compiled with.
    NotInModule {
        /// What the emitter asked for (`collide(Colliders)`, `events(["Hit"])`, `neighbors(..)`).
        what: String,
        /// The module.
        module: &'static str,
        /// The `#[particles(..)]` attribute that adds it.
        attribute: &'static str,
    },
}

impl std::fmt::Display for DefineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DefineError::AlreadyDefined(t) => {
                write!(f, "emitter type `{}` is already defined", t.name())
            }
            DefineError::ModuleNotRegistered(m) => write!(
                f,
                "the module `{m}` of this emitter is not registered: call \
                 `add_vfx_module::<..>()` (or `add_particle_module`) for it"
            ),
            DefineError::MissingRole {
                renderer,
                layout,
                role,
                suggestion,
            } => write!(
                f,
                "the `{renderer}` renderer needs a `#[particle({role})]` field in the layout \
                 `{layout}`: add `{suggestion}`"
            ),
            DefineError::Incompatible { renderer, with } => {
                write!(
                    f,
                    "the `{renderer}` renderer cannot be combined with {with}"
                )
            }
            DefineError::NotInModule {
                what,
                module,
                attribute,
            } => write!(
                f,
                "the emitter asks for {what}, but the module `{module}` was not compiled with it: \
                 add `{attribute}` to its `#[particles(..)]`"
            ),
        }
    }
}

impl std::error::Error for DefineError {}

/// What the owner can know about an instance, without a GPU round trip, and what it knows from
/// the readback (a few frames old).
#[derive(Clone, Debug, Default)]
pub struct InstanceReport {
    /// Live particles in the instance's slice, from the latest counters readback (`None` until
    /// the first one arrives).
    pub alive: Option<u32>,
    /// `FrameCount` of the frame `alive` describes.
    pub readback_frame: u32,
    /// `FrameCount` of the last frame this instance asked for spawns in.
    pub last_spawn_frame: u32,
    /// Spawns requested since the start.
    pub spawned_total: u64,
    /// Frames the arena has processed for this instance (it skips a frame while shaders compile).
    pub steps: u32,
    /// The instance was outside every camera's frustum this frame.
    pub culled: bool,
    /// Spawns that found no free slot (readback).
    pub dropped: u32,
    history: VecDeque<(u32, u64)>,
}

impl InstanceReport {
    /// `(FrameCount, spawns requested up to it)`, one per frame, for the last 240 frames.
    pub fn history(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.history.iter().copied()
    }

    /// Spawns requested up to `FrameCount` `frame` (within the last 240 frames), for checking
    /// counts read from the GPU against their frame.
    pub fn spawned_until(&self, frame: u32) -> Option<u64> {
        self.history
            .iter()
            .rev()
            .find(|(f, _)| *f <= frame)
            .map(|(_, t)| *t)
    }
}

/// One type as the debug tools see it.
#[cfg(feature = "debug")]
pub(crate) struct DebugType<'a> {
    pub key: EmitterType,
    pub name: &'a str,
    pub module: &'static str,
    /// Instance rows in use (0: nothing runs, nothing is recorded).
    pub rows: u32,
    pub buffers: &'a ParticleBuffers,
    pub state: &'a mut crate::debug::ArenaDebug,
}

/// A type's counters (the type row of the counters buffer), read back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TypeCounters {
    /// `FrameCount` of the frame read.
    pub frame: u32,
    /// Readbacks received.
    pub updates: u64,
    /// Drawn particles (with [`Emitter::with_stats`]).
    pub alive: u32,
    /// Inversions in the order of the drawn keys (with `with_stats`; 0 with `BackToFront`).
    pub inversions: u32,
    /// Particles below the visible floor after collision (with `ParticleCollision::floor`).
    pub tunnel: u32,
    /// Spawns since the start.
    pub born: u32,
    /// Deaths written as sub-emitter events since the start (only in a type with children).
    pub deaths: u32,
    /// Spawns that found no free slot since the start.
    pub dropped: u32,
    /// Collisions with an analytic collider or the scene depth that were faster than the
    /// response's `event_speed`, since the start.
    pub collisions: u32,
    /// Collision events that did not fit the type's hit buffer, since the start
    /// ([`Emitter::hit_capacity`]).
    pub hits_dropped: u32,
    /// Collision events waiting for the children when the counters were read (emptied every
    /// frame by the children's events phase).
    pub hits_pending: u32,
    /// Events of its parent the type's children-phase read in the last frame (a child type).
    pub parent_events: u32,
}

/// What the CPU knows about a type's typed events (see [`ParticleEvent`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventStats {
    /// Events the GPU wrote since the start (as of the last readback).
    pub written: u64,
    /// Events delivered as messages since the start.
    pub delivered: u64,
    /// Events lost because the ring wrapped before the CPU read them (the **overflow counter**):
    /// raise `events(.., capacity = N)`.
    pub lost: u64,
    /// Readbacks of the ring received.
    pub readbacks: u64,
}

/// One `VfxCommands::emit` record.
#[derive(Clone, Copy, Debug)]
struct EmitRecord {
    position: Vec3,
    normal: Vec3,
    count: u32,
    user: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowState {
    Free,
    Active,
    /// Released: its slice is cleared in the next frame.
    Releasing,
    /// The clearing frame went out: free again from the next one.
    Cleared,
}

struct Row {
    state: RowState,
    generation: u32,
    /// Allocation order, for `Steal`.
    started: u64,
    /// A slice `VfxCommands::emit` spawns into (not an instance of an owner).
    emit: bool,
    input: InstanceInput,
    /// Clear the slice in the next upload (a new tenant, a stolen slice, an immediate stop).
    reset: bool,
    /// Owner-requested spawns not yet recorded.
    pending_extra: u32,
    prev_matrix: Mat4,
    have_prev: bool,
    prev_time: f32,
    /// `FrameCount` of the first frame the arena processed for this instance: the counters read
    /// back before it describe the slice's previous tenant.
    first_frame: u32,
    /// One accumulator per spawner.
    acc: Vec<f32>,
    frames: u32,
    /// Where the instance has been (time, position), for the bounds.
    path: VecDeque<(f32, Vec3)>,
    culled: bool,
    spawned_total: u64,
    last_spawn_frame: u32,
    history: VecDeque<(u32, u64)>,
    child_links: [u32; 4],
    /// Particles sent to this slice by emits (balances the emit slices).
    emit_load: u64,
}

impl Row {
    fn free() -> Self {
        Self {
            state: RowState::Free,
            generation: 0,
            started: 0,
            emit: false,
            input: InstanceInput::default(),
            reset: false,
            pending_extra: 0,
            prev_matrix: Mat4::IDENTITY,
            have_prev: false,
            prev_time: -1.0,
            first_frame: u32::MAX,
            acc: Vec::new(),
            frames: 0,
            path: VecDeque::new(),
            culled: false,
            spawned_total: 0,
            last_spawn_frame: 0,
            history: VecDeque::new(),
            child_links: [NONE; 4],
            emit_load: 0,
        }
    }
}

/// The GPU side of an arena, created by the `init` system of the type's module.
struct ArenaGpu {
    buffers: ParticleBuffers,
    /// What the module's `#[mesh_sampler]` triangle table was built from (`None`: still the dummy).
    sampler: Option<SamplerState>,
    owned: Vec<Entity>,
    /// The counters are read back (see [`Arena::wants_mirror`]): their rows go into the app's one
    /// batched readback ([`ParticleTypes::readback`]); a type that nobody reads (a
    /// `ParticleEffect`) has none.
    mirror: bool,
    /// The typed-event ring is read back too (a module with `events(..)`).
    event_mirror: bool,
    /// The debug tools' mirrors (the NaN check's and the picker's result buffers).
    #[cfg_attr(not(feature = "debug"), allow(dead_code))]
    debug: crate::debug::ArenaDebug,
    table_len: u32,
    requests_len: u32,
}

/// A sub-emitter link: this type's instances spawn where the parent's particles die.
#[derive(Clone, Copy, Debug)]
struct ParentRef {
    parent: EmitterType,
    per_event: u32,
    /// Which of the parent instance's `children` this type's rows go in.
    slot: u32,
    kind: EventKind,
}

struct Arena {
    key: EmitterType,
    name: String,
    def: Emitter,
    stride: u32,
    cap: u32,
    rows_total: u32,
    rows: Vec<Row>,
    free: BTreeSet<u32>,
    /// One past the highest row in use (not free): the dispatches cover `hw * stride` slots. It
    /// grows when a row is allocated and shrinks, at the start of a frame, when the rows on top
    /// are free again (rows are allocated lowest first, so a type that has gone quiet stops
    /// costing threads for its busiest moment).
    hw: u32,
    emit_rows: Vec<u32>,
    emits: Vec<EmitRecord>,
    requests: Vec<SpawnRequest>,
    table: Vec<ParticleInstance>,
    frame: u32,
    gpu: Option<ArenaGpu>,
    parent: Option<ParentRef>,
    children: Vec<EmitterType>,
    started_counter: u64,
    /// Latest counters readback.
    latest: Vec<u32>,
    latest_frame: u32,
    latest_updates: u64,
    /// Latest readback of the measured bounds (`Bounds::Gpu`): 8 words per row.
    bounds_words: Vec<u32>,
    bounds_frame: u32,
    bounds_updates: u64,
    // Saturation.
    refused: u64,
    stolen: u64,
    emitted: u64,
    emits_dropped: u64,
    last_dropped_gpu: u32,
    last_sign: Option<u32>,
    warned: bool,
    culled_rows: u32,
    /// An owner asked for the counters (it detects the end of an instance by readback).
    readback: bool,
    events: EventState,
    warned_events: bool,
    /// The render layers the type's draw entity has been given (layer 0 until an instance says
    /// otherwise).
    draw_layers: RenderLayers,
}

/// What the CPU has done with a type's typed-event ring.
#[derive(Default)]
struct EventState {
    /// Sequence number of the next event the CPU has not seen.
    next_seq: u32,
    updates: u64,
    stats: EventStats,
}

impl Arena {
    fn new(key: EmitterType, def: Emitter) -> Self {
        let cap = def.instance_capacity();
        let stride = slice_stride(cap);
        let budget = def.budget.unwrap_or(cap).max(cap);
        let mut rows_total = (budget / stride).max(1);
        if rows_total > MAX_ROWS {
            warn!(
                "emitter type `{}`: budget {budget} / slice {stride} is {rows_total} slices; \
                 clamped to {MAX_ROWS}",
                key.name()
            );
            rows_total = MAX_ROWS;
        }
        let name = if key.name().is_empty() {
            format!("{}#{:08x}", def.module_name, key.id() as u32)
        } else {
            key.name().to_string()
        };
        Self {
            key,
            name,
            stride,
            cap,
            rows_total,
            rows: (0..rows_total).map(|_| Row::free()).collect(),
            free: (0..rows_total).collect(),
            hw: 0,
            emit_rows: Vec::new(),
            emits: Vec::new(),
            requests: Vec::new(),
            table: Vec::new(),
            frame: 0,
            gpu: None,
            parent: None,
            children: Vec::new(),
            started_counter: 0,
            latest: Vec::new(),
            latest_frame: 0,
            latest_updates: 0,
            bounds_words: Vec::new(),
            bounds_frame: 0,
            bounds_updates: 0,
            refused: 0,
            stolen: 0,
            emitted: 0,
            emits_dropped: 0,
            last_dropped_gpu: 0,
            last_sign: None,
            warned: false,
            culled_rows: 0,
            readback: false,
            events: EventState::default(),
            warned_events: false,
            draw_layers: RenderLayers::default(),
            def,
        }
    }

    /// Does anything read this type's counters? A named type always does (saturation is reported
    /// from them); a derived one (a set's inline emitter, a `ParticleEffect`) only with
    /// `with_stats` or when an owner needs the readback.
    fn wants_mirror(&self) -> bool {
        self.def.stats || self.readback || !self.key.name().is_empty()
    }

    /// Does the type write typed events the CPU reads?
    fn has_events(&self) -> bool {
        self.def.module_info.has_event
            && self
                .def
                .events
                .as_ref()
                .is_none_or(|v| v.iter().any(|n| n == self.def.event_name))
    }

    fn slices_used(&self) -> u32 {
        self.rows_total - self.free.len() as u32
    }

    fn sign(&mut self, frame: u32) {
        self.last_sign = Some(frame);
    }

    fn row_alive(&self, row: u32) -> Option<u32> {
        let base = c::row(row as usize);
        if self.latest.len() <= base + c::CURSOR || self.latest_updates == 0 {
            return None;
        }
        // Counters read back before the instance's first frame are its slice's previous tenant's.
        if self
            .rows
            .get(row as usize)
            .is_none_or(|r| self.latest_frame < r.first_frame)
        {
            return None;
        }
        let dead = self.latest[base + c::DEAD];
        let cursor = self.latest[base + c::CURSOR];
        Some(self.cap.saturating_sub(dead) + cursor.min(dead))
    }

    /// What the GPU measured for `row` (`Bounds::Gpu`), as of the last readback.
    fn measured(&self, row: u32) -> Measured {
        let base = row as usize * 8;
        if self.bounds_updates == 0
            || self
                .rows
                .get(row as usize)
                .is_none_or(|r| self.bounds_frame < r.first_frame)
            || self.bounds_words.len() < base + 8
        {
            return Measured::Unknown;
        }
        match decode_bounds(&self.bounds_words[base..base + 8]) {
            Some((lo, hi, speed)) => Measured::Box { lo, hi, speed },
            None => Measured::Empty,
        }
    }

    /// Takes a free row (the lowest, to keep the high-water mark low).
    fn alloc(&mut self) -> Option<u32> {
        let r = self.free.pop_first()?;
        Some(r)
    }

    fn init_row(&mut self, row: u32, input: InstanceInput, emit: bool) {
        self.started_counter += 1;
        let spawners = self.def.spawns.len();
        let r = &mut self.rows[row as usize];
        let generation = r.generation.wrapping_add(1);
        *r = Row::free();
        r.generation = generation;
        r.state = RowState::Active;
        r.started = self.started_counter;
        r.emit = emit;
        r.pending_extra = input.extra_spawns;
        r.input = InstanceInput {
            extra_spawns: 0,
            ..input
        };
        r.reset = true;
        r.acc = vec![0.0; spawners];
        self.hw = self.hw.max(row + 1);
    }
}

/// What the GPU's bounds reduction says about an instance (see [`Arena::measured`]).
enum Measured {
    /// No reading of this tenant has arrived yet.
    Unknown,
    /// It has no live particles.
    Empty,
    /// The world box of its live particles and their top speed.
    Box { lo: Vec3, hi: Vec3, speed: f32 },
}

/// Decodes a row of [`ParticleBuffers::bounds`](crate::ParticleBuffers::bounds): the world box
/// `(min, max)` of the instance's live particles and their top speed, or `None` when it has none.
/// The box is stored as order-preserving integers so the GPU can reduce it with integer atomics.
pub fn decode_bounds(row: &[u32]) -> Option<(Vec3, Vec3, f32)> {
    if row.len() < 8 || row[7] == 0 {
        return None;
    }
    let f = |u: u32| {
        if u & 0x8000_0000 != 0 {
            f32::from_bits(u & 0x7fff_ffff)
        } else {
            f32::from_bits(!u)
        }
    };
    Some((
        Vec3::new(f(row[0]), f(row[1]), f(row[2])),
        Vec3::new(f(row[3]), f(row[4]), f(row[5])),
        f32::from_bits(row[6]),
    ))
}

/// What the emitter asks of its module (collision sources, events, neighbours), against what the
/// module was compiled with.
fn check_world_settings(e: &Emitter) -> Result<(), DefineError> {
    let info = e.module_info;
    let missing = |what: String, attribute: &'static str| DefineError::NotInModule {
        what,
        module: e.module_name,
        attribute,
    };
    for c in &e.collide_requested {
        match c {
            crate::Collide::Depth if info.collide != ParticleCollide::Depth => {
                return Err(missing("`collide([Depth])`".into(), "collide = Depth"));
            }
            crate::Collide::Colliders if !info.colliders => {
                return Err(missing(
                    "`collide([Colliders])`".into(),
                    "collide = Colliders",
                ));
            }
            _ => {}
        }
    }
    if let Some(names) = &e.events {
        for n in names {
            if !info.has_event || n != e.event_name {
                return Err(missing(
                    format!("the event `{n}`"),
                    "events(YourEvent, capacity = N)",
                ));
            }
        }
    }
    if e.neighbors.is_some() && info.neighbors.is_none() {
        return Err(missing("`neighbors(..)`".into(), "neighbors(radius = ..)"));
    }
    Ok(())
}

/// The roles each renderer reads, against the layout's.
fn check_render_roles(e: &Emitter) -> Result<(), DefineError> {
    let Some(render) = &e.render else {
        return Ok(());
    };
    let has = |r: Role| e.layout_roles.contains(&r);
    let missing = |renderer, role, suggestion| DefineError::MissingRole {
        renderer,
        layout: e.layout_name,
        role,
        suggestion,
    };
    match render.shape() {
        ParticleShape::Stretched if !has(Role::Velocity) => Err(missing(
            "stretched",
            "velocity",
            "#[particle(velocity)] vel: Vec3",
        )),
        ParticleShape::Ribbon if !has(Role::RibbonId) => Err(missing(
            "ribbon",
            "ribbon_id",
            "#[particle(ribbon_id)] trail: u32",
        )),
        ParticleShape::Ribbon if !has(Role::RibbonOrder) => Err(missing(
            "ribbon",
            "ribbon_order",
            "#[particle(ribbon_order)] seq: u32",
        )),
        ParticleShape::Ribbon if e.module_collides => Err(DefineError::Incompatible {
            renderer: "ribbon",
            with: "`collide = Depth` (a ribbon is ordered by its points, not by depth)",
        }),
        _ => Ok(()),
    }
}

/// The emitter types of the app: their arenas, instance tables and the queue of
/// `VfxCommands::emit` records. See the [module](self).
#[derive(Resource, Default)]
pub struct ParticleTypes {
    arenas: HashMap<EmitterType, Arena>,
    order: Vec<EmitterType>,
    registered: HashSet<TypeId>,
    /// `FrameCount` of the frame in progress.
    now: u32,
    /// The entity of the app's one [`BatchMirror`]: the counters and event rings of every type
    /// that is read come back through **one** staging buffer and one `map_async` a frame.
    readback: Option<Entity>,
}

impl ParticleTypes {
    pub(crate) fn register_module(&mut self, module: TypeId) {
        self.registered.insert(module);
    }

    /// Defines the emitter type `ty`. The arena's GPU buffers are created in the next
    /// `PreUpdate` (by the system of the emitter's module).
    pub fn define(&mut self, ty: &EmitterType, emitter: Emitter) -> Result<(), DefineError> {
        if self.arenas.contains_key(ty) {
            return Err(DefineError::AlreadyDefined(*ty));
        }
        if !self.registered.contains(&emitter.type_id) {
            return Err(DefineError::ModuleNotRegistered(emitter.module_name));
        }
        check_render_roles(&emitter)?;
        check_world_settings(&emitter)?;
        self.order.push(*ty);
        self.arenas.insert(*ty, Arena::new(*ty, emitter));
        Ok(())
    }

    /// Is `ty` defined?
    pub fn is_defined(&self, ty: &EmitterType) -> bool {
        self.arenas.contains_key(ty)
    }

    /// The definition of `ty`.
    pub fn emitter(&self, ty: &EmitterType) -> Option<&Emitter> {
        self.arenas.get(ty).map(|a| &a.def)
    }

    /// Changes the collision response of `ty` (read every frame).
    pub fn set_collision(&mut self, ty: &EmitterType, collision: crate::ParticleCollision) {
        if let Some(a) = self.arenas.get_mut(ty) {
            a.def.collision = collision;
        }
    }

    /// Replaces what an arena reads **every frame** in the definition of `ty` with `emitter`'s:
    /// the spawners, `max_lifetime`, the bounds, `simulate_when_culled`, `max_emits_per_frame`,
    /// the collision response, the seed and the budget policy. Live instances keep their
    /// particles and their clocks (a hot reload of an effect's schedule). Everything the arena
    /// was built from (the module type, the capacity, the budget, the renderer and its material,
    /// the sort order, the stats stage) cannot change under live instances: the caller compares
    /// those and removes and redefines the type when they differ. Returns `false` if `ty` is not
    /// defined.
    pub fn redefine_live(&mut self, ty: &EmitterType, emitter: &Emitter) -> bool {
        let Some(a) = self.arenas.get_mut(ty) else {
            return false;
        };
        a.def.spawns = emitter.spawns.clone();
        a.def.max_lifetime = emitter.max_lifetime;
        a.def.bounds = emitter.bounds;
        a.def.simulate_when_culled = emitter.simulate_when_culled;
        a.def.max_emits_per_frame = emitter.max_emits_per_frame;
        a.def.collision = emitter.collision;
        a.def.seed = emitter.seed;
        a.def.policy = emitter.policy;
        a.def.collide_depth = emitter.collide_depth;
        a.def.collide_colliders = emitter.collide_colliders;
        a.def.collide_layers = emitter.collide_layers;
        a.def.field_layers = emitter.field_layers;
        a.def.events = emitter.events.clone();
        true
    }

    /// Binds module `#[param]` fields to the instances' parameters, **per instance**: `binds` is
    /// `(field, first float of `InstanceInput::params`, components)`. The module reads
    /// `<field>_for(in.instance)` in WESL and gets the instance's own value where the field is bound
    /// and the module's value elsewhere. A field that is not bindable (`ParticleModule::bindable_params`)
    /// or whose component count differs is ignored. Live: no rebuild.
    pub fn set_param_binds(&mut self, ty: &EmitterType, binds: &[(String, u32, u32)]) {
        if let Some(a) = self.arenas.get_mut(ty)
            && a.def.param_binds != binds
        {
            a.def.param_binds = binds.to_vec();
        }
    }

    /// Asks for the type's counters to be read back (an owner that finds the end of an instance by
    /// readback: `VfxPlayer` does it for emitters without a `max_lifetime`). Named types and types
    /// with `with_stats` always are.
    pub fn require_readback(&mut self, ty: &EmitterType) {
        if let Some(a) = self.arenas.get_mut(ty) {
            a.readback = true;
        }
    }

    /// The types, in the order they were defined.
    pub fn types(&self) -> impl Iterator<Item = &EmitterType> {
        self.order.iter()
    }

    /// Calls `f` for every type that has its GPU buffers: what the debug tools (the NaN check and
    /// the picker) need to record and to read back.
    #[cfg(feature = "debug")]
    pub(crate) fn each_debug(&mut self, mut f: impl FnMut(DebugType<'_>)) {
        for key in self.order.clone() {
            let Some(a) = self.arenas.get_mut(&key) else {
                continue;
            };
            let Some(g) = a.gpu.as_mut() else { continue };
            f(DebugType {
                key,
                name: &a.name,
                module: a.def.module_name(),
                rows: a.hw,
                buffers: &g.buffers,
                state: &mut g.debug,
            });
        }
    }

    /// The types whose emitter uses the module named `module` (`ParticleModule::NAME`), in the
    /// order they were defined: how to find the (unnamed) types a `Vfx` made for its emitters.
    pub fn types_of_module(&self, module: &str) -> Vec<EmitterType> {
        self.order
            .iter()
            .filter(|t| {
                self.arenas
                    .get(*t)
                    .is_some_and(|a| a.def.module_name() == module)
            })
            .copied()
            .collect()
    }

    /// Makes `child` a sub-emitter of `parent`: `per_death` particles of a `child` instance spawn
    /// where each particle of the linked `parent` instance dies, in the same frame (link the
    /// instances with [`link_instances`](Self::link_instances)). A parent has up to four
    /// children types. Idempotent.
    pub fn link_parent(
        &mut self,
        child: &EmitterType,
        parent: &EmitterType,
        per_death: u32,
    ) -> bool {
        self.link_parent_kind(child, parent, per_death, EventKind::Death)
    }

    /// Makes `child` a sub-emitter of `parent` for the events of `kind`: its deaths
    /// ([`link_parent`](Self::link_parent)) or its collisions (`Spawn::on_collision_of`; the parent's
    /// module needs `collide = Colliders` or `Depth`). A child has one parent and one kind; a parent
    /// has up to four children types, of either kind. Idempotent.
    pub fn link_parent_kind(
        &mut self,
        child: &EmitterType,
        parent: &EmitterType,
        per_event: u32,
        kind: EventKind,
    ) -> bool {
        if !self.arenas.contains_key(child) || !self.arenas.contains_key(parent) {
            return false;
        }
        if let Some(p) = self.arenas.get(child).and_then(|a| a.parent) {
            return p.parent == *parent && p.kind == kind;
        }
        let Some(pa) = self.arenas.get_mut(parent) else {
            return false;
        };
        if kind == EventKind::Collision {
            let i = pa.def.module_info;
            if !(i.colliders || i.collide == ParticleCollide::Depth) {
                warn!(
                    "emitter type `{}`: `{}` is `on_collision_of`, but the module `{}` does not \
                     collide (`collide = Colliders` or `Depth`)",
                    pa.name,
                    child.name(),
                    pa.def.module_name
                );
                return false;
            }
        }
        if pa.children.len() >= 4 {
            warn!(
                "emitter type `{}` already has four sub-emitters; `{}` was not linked",
                pa.name,
                child.name()
            );
            return false;
        }
        let slot = pa.children.len() as u32;
        pa.children.push(*child);
        if let Some(ca) = self.arenas.get_mut(child) {
            ca.parent = Some(ParentRef {
                parent: *parent,
                per_event,
                slot,
                kind,
            });
        }
        true
    }

    /// Links a child instance to the parent instance whose deaths it receives (they must be
    /// instances of linked types).
    pub fn link_instances(&mut self, parent: InstanceId, child: InstanceId) -> bool {
        let Some(slot) = self
            .arenas
            .get(&child.ty)
            .and_then(|a| a.parent)
            .filter(|p| p.parent == parent.ty)
            .map(|p| p.slot as usize)
        else {
            return false;
        };
        if !self.valid(child) {
            return false;
        }
        let Some(pa) = self.arenas.get_mut(&parent.ty) else {
            return false;
        };
        match pa.rows.get_mut(parent.row as usize) {
            Some(r) if r.generation == parent.generation && r.state == RowState::Active => {
                r.child_links[slot] = child.row;
                true
            }
            _ => false,
        }
    }

    fn valid(&self, id: InstanceId) -> bool {
        self.arenas
            .get(&id.ty)
            .and_then(|a| a.rows.get(id.row as usize))
            .is_some_and(|r| r.generation == id.generation && r.state == RowState::Active)
    }

    /// Does `id` still name a running instance (it was not released, and did not lose its slice
    /// to a steal)?
    pub fn is_running(&self, id: InstanceId) -> bool {
        self.valid(id)
    }

    /// Starts an instance of `ty`: a slice and a table row, no GPU buffer. The slice is cleared
    /// before its first frame.
    pub fn start(
        &mut self,
        ty: &EmitterType,
        input: InstanceInput,
    ) -> Result<InstanceId, StartError> {
        let now = self.now;
        let Some(a) = self.arenas.get_mut(ty) else {
            return Err(StartError::UnknownType);
        };
        let row = match a.alloc() {
            Some(r) => r,
            None => match a.def.policy {
                BudgetPolicy::Skip => {
                    a.refused += 1;
                    a.sign(now);
                    return Err(StartError::BudgetFull);
                }
                BudgetPolicy::Steal => {
                    // The oldest running instance (never an emit slice).
                    let victim = a
                        .rows
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.state == RowState::Active && !r.emit)
                        .min_by_key(|(_, r)| r.started)
                        .map(|(i, _)| i as u32);
                    let Some(v) = victim else {
                        a.refused += 1;
                        a.sign(now);
                        return Err(StartError::BudgetFull);
                    };
                    a.stolen += 1;
                    a.sign(now);
                    v
                }
            },
        };
        a.init_row(row, input, false);
        Ok(InstanceId {
            ty: *ty,
            row,
            generation: a.rows[row as usize].generation,
        })
    }

    /// Sets what the instance does this frame. Returns `false` if the instance is gone.
    pub fn set_input(&mut self, id: InstanceId, input: InstanceInput) -> bool {
        match self
            .arenas
            .get_mut(&id.ty)
            .and_then(|a| a.rows.get_mut(id.row as usize))
        {
            Some(r) if r.generation == id.generation && r.state == RowState::Active => {
                r.pending_extra = r.pending_extra.saturating_add(input.extra_spawns);
                r.input = InstanceInput {
                    extra_spawns: 0,
                    ..input
                };
                true
            }
            _ => false,
        }
    }

    /// The input currently set on the instance.
    pub fn input(&self, id: InstanceId) -> Option<&InstanceInput> {
        self.arenas
            .get(&id.ty)
            .and_then(|a| a.rows.get(id.row as usize))
            .filter(|r| r.generation == id.generation && r.state == RowState::Active)
            .map(|r| &r.input)
    }

    /// Clears the instance's particles on the next frame (an immediate stop, a restart).
    pub fn reset(&mut self, id: InstanceId) {
        if let Some(r) = self
            .arenas
            .get_mut(&id.ty)
            .and_then(|a| a.rows.get_mut(id.row as usize))
            && r.generation == id.generation
            && r.state == RowState::Active
        {
            r.reset = true;
            r.prev_time = -1.0;
            r.have_prev = false;
            r.acc.iter_mut().for_each(|a| *a = 0.0);
        }
    }

    /// Releases the instance: its particles are cleared and its slice goes back to the free list.
    pub fn release(&mut self, id: InstanceId) {
        let Some(a) = self.arenas.get_mut(&id.ty) else {
            return;
        };
        if let Some(r) = a.rows.get_mut(id.row as usize)
            && r.generation == id.generation
            && r.state == RowState::Active
        {
            r.state = RowState::Releasing;
        }
    }

    /// What is known about the instance.
    pub fn report(&self, id: InstanceId) -> Option<InstanceReport> {
        let a = self.arenas.get(&id.ty)?;
        let r = a.rows.get(id.row as usize)?;
        if r.generation != id.generation || r.state != RowState::Active {
            return None;
        }
        let dropped = a
            .latest
            .get(c::row(id.row as usize) + c::INSTANCE_DROPPED)
            .copied()
            .unwrap_or(0);
        Some(InstanceReport {
            alive: a.row_alive(id.row),
            readback_frame: a.latest_frame,
            last_spawn_frame: r.last_spawn_frame,
            spawned_total: r.spawned_total,
            steps: r.frames,
            culled: r.culled,
            dropped,
            history: r.history.clone(),
        })
    }

    /// Spawns the CPU requested for the type (all its instances, emits excluded) up to
    /// `FrameCount` `frame`, within the last 240 frames: compare with [`TypeCounters::born`] at
    /// [`TypeCounters::frame`].
    pub fn spawned_until(&self, ty: &EmitterType, frame: u32) -> Option<u64> {
        let a = self.arenas.get(ty)?;
        let mut total = 0u64;
        let mut any = false;
        for r in a
            .rows
            .iter()
            .filter(|r| r.state == RowState::Active && !r.emit)
        {
            if let Some((_, t)) = r.history.iter().rev().find(|(f, _)| *f <= frame) {
                total += *t;
                any = true;
            }
        }
        any.then_some(total)
    }

    /// Spawns the CPU requested for the type since its instances started (all running
    /// instances, emits excluded).
    pub fn spawned_total(&self, ty: &EmitterType) -> u64 {
        self.arenas.get(ty).map_or(0, |a| {
            a.rows
                .iter()
                .filter(|r| r.state == RowState::Active && !r.emit)
                .map(|r| r.spawned_total)
                .sum()
        })
    }

    /// The type's counters from the latest readback.
    pub fn counters(&self, ty: &EmitterType) -> Option<TypeCounters> {
        let a = self.arenas.get(ty)?;
        let v = &a.latest;
        if v.len() < c::STRIDE {
            return Some(TypeCounters::default());
        }
        Some(TypeCounters {
            frame: a.latest_frame,
            updates: a.latest_updates,
            alive: v[c::ALIVE],
            inversions: v[c::INVERSIONS],
            tunnel: v[c::TUNNEL],
            born: v[c::BORN],
            deaths: v[c::DEATHS],
            dropped: v[c::DROPPED],
            collisions: v[c::COLLISIONS],
            hits_dropped: v[c::HITS_DROPPED],
            hits_pending: v[c::HITS],
            parent_events: v[c::PARENT_EVENTS],
        })
    }

    /// What the CPU has done with the type's typed events: how many it delivered and how many the
    /// ring lost (the overflow counter).
    pub fn event_stats(&self, ty: &EmitterType) -> Option<EventStats> {
        self.arenas.get(ty).map(|a| a.events.stats)
    }

    /// The type's GPU buffers, once its arena exists.
    pub fn buffers(&self, ty: &EmitterType) -> Option<&ParticleBuffers> {
        self.arenas.get(ty)?.gpu.as_ref().map(|g| &g.buffers)
    }

    /// Slice size of the type, in slots (the `capacity` rounded up), and the slices it has.
    pub fn geometry(&self, ty: &EmitterType) -> Option<(u32, u32)> {
        self.arenas.get(ty).map(|a| (a.stride, a.rows_total))
    }

    /// Queues `count` particles at `position` for the type `ty`, with `normal` and `user` for
    /// `SpawnInput.emit_*`. Batched: every emit of a frame is one upload and one spawn dispatch
    /// per type. No entity is created. Returns `false` if the type is not defined or the frame's
    /// records are full (counted in the diagnostics).
    pub fn emit(
        &mut self,
        ty: &EmitterType,
        position: Vec3,
        normal: Vec3,
        count: u32,
        user: u32,
    ) -> bool {
        let now = self.now;
        let Some(a) = self.arenas.get_mut(ty) else {
            return false;
        };
        if count == 0 {
            return true;
        }
        if a.emits.len() as u32 >= a.def.max_emits_per_frame {
            a.emits_dropped += u64::from(count);
            a.sign(now);
            return false;
        }
        a.emits.push(EmitRecord {
            position,
            normal,
            count,
            user,
        });
        true
    }

    /// Removes a type and despawns what its arena created (its draw entity and jobs). For private
    /// types whose owner went away.
    pub fn remove(&mut self, ty: &EmitterType, commands: &mut Commands) {
        if let Some(a) = self.arenas.remove(ty) {
            self.order.retain(|t| t != ty);
            if let Some(g) = a.gpu {
                for e in g.owned {
                    if let Ok(mut c) = commands.get_entity(e) {
                        c.despawn();
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------------------------------------
// Diagnostics
// --------------------------------------------------------------------------------------------

/// What one type reports (see [`ParticleDiagnostics`]).
#[derive(Clone, Debug, Default)]
pub struct TypeDiagnostics {
    /// The type's name (`impact_sparks`; `<module>#<hash>` for a derived type).
    pub name: String,
    /// Dispatches the type recorded in the last frame (begin, update, spawns, events, compact,
    /// sort, gather...): the same number with one instance or a thousand.
    pub dispatches: u32,
    /// Running instances (owner instances; the emit slices are not counted).
    pub instances: u32,
    /// Running instances outside every camera's frustum.
    pub culled: u32,
    /// Slices of the arena, and how many are taken (instances and emit slices).
    pub slices_total: u32,
    /// Slices taken.
    pub slices_used: u32,
    /// Slices the dispatches cover: one past the highest slice in use. It follows the busiest
    /// instance *now*, not the busiest moment since the start, so a type that went quiet stops
    /// costing threads for the slices it no longer uses.
    pub slices_covered: u32,
    /// Particles in the whole arena (`slices_total * stride`).
    pub budget: u32,
    /// Live particles (readback, culled instances included).
    pub alive: u32,
    /// Drawn particles (readback, with `with_stats`).
    pub drawn: u32,
    /// Instances that could not start (`Skip`), since the start.
    pub refused: u64,
    /// Instances that lost their slice to another (`Steal`), since the start.
    pub stolen: u64,
    /// Spawns that found no free slot in their slice (readback), since the start.
    pub dropped_spawns: u32,
    /// Emits accepted, and particles of emits the frame's records could not take.
    pub emits: u64,
    /// Emitted particles dropped because the frame's records were full.
    pub emits_dropped: u64,
    /// **Saturated**: in the last 60 frames an instance was refused or stole a slice, spawns found
    /// no free slot, or emits were dropped. The type's budget (or `capacity`) is too small for
    /// what the game asks.
    pub saturated: bool,
}

/// Per-type numbers for the inspector, tests and the game's own HUD: dispatches per frame, slices,
/// live particles and **saturation**. Updated every frame after the dispatches are recorded.
#[derive(Resource, Default, Debug)]
pub struct ParticleDiagnostics {
    /// Frames counted.
    pub frame: u32,
    /// Dispatches all types recorded in the last frame.
    pub dispatches: u32,
    /// Per type, in definition order.
    pub types: Vec<TypeDiagnostics>,
    counts: HashMap<EmitterType, u32>,
}

impl ParticleDiagnostics {
    pub(crate) fn begin_frame(&mut self) {
        self.counts.clear();
        self.dispatches = 0;
    }

    pub(crate) fn add_dispatches(&mut self, ty: EmitterType, n: u32) {
        *self.counts.entry(ty).or_default() += n;
        self.dispatches += n;
    }

    /// The numbers of the type named `name`.
    pub fn get(&self, name: &str) -> Option<&TypeDiagnostics> {
        self.types.iter().find(|t| t.name == name)
    }

    /// Is any type saturated?
    pub fn any_saturated(&self) -> bool {
        self.types.iter().any(|t| t.saturated)
    }
}

// --------------------------------------------------------------------------------------------
// Systems
// --------------------------------------------------------------------------------------------

/// Ordering point: the `init::<M>` systems run before it.
fn init_marker() {}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ParticleTypes>()
        .init_resource::<ParticleDiagnostics>()
        .add_systems(
            PreUpdate,
            (
                tick.in_set(ParticleSystems::Tick),
                ensure_events
                    .in_set(ParticleSystems::Init)
                    .after(init_marker),
                init_marker.in_set(ParticleSystems::Init),
                (feed_readback, read_counters, diagnostics)
                    .chain()
                    .after(ParticleSystems::Record),
            ),
        );
}

pub(crate) fn add_systems<M: ParticleModule>(app: &mut App) {
    app.world_mut()
        .resource_mut::<ParticleTypes>()
        .register_module(TypeId::of::<M>());
    app.add_systems(
        PreUpdate,
        (
            init::<M>.in_set(ParticleSystems::Init).before(init_marker),
            prepare::<M>.in_set(ParticleSystems::Prepare),
        ),
    );
    if M::info().has_event {
        app.add_message::<ParticleEvent<M::Event>>().add_systems(
            PreUpdate,
            deliver_events::<M>.after(ParticleSystems::Record),
        );
    }
}

/// A typed event a module's hook emitted on the GPU (`emit_event(..)` in `on_collide` or
/// `on_death`), as a Bevy **message**: read it with `MessageReader<ParticleEvent<T>>`.
///
/// # Latency
///
/// Events travel GPU to CPU through a ring buffer and a readback that never stalls the frame: they
/// arrive **about 2 frames** (up to 3) after the frame that produced them (`age` says how many,
/// measured). Several frames' events can arrive together. Order within the type is the order the
/// GPU wrote them in, which is not deterministic across particles of the same frame.
///
/// # Capacity
///
/// The ring holds `events(.., capacity = N)` records (default 256) per emitter type; events the CPU
/// did not read before the ring wrapped are **lost and counted**
/// ([`ParticleTypes::event_stats`]), never silent.
#[derive(Message, Clone, Debug)]
pub struct ParticleEvent<T> {
    /// The emitter type whose particle emitted it.
    pub emitter: EmitterType,
    /// Where it happened (world space).
    pub position: Vec3,
    /// The particle's velocity.
    pub velocity: Vec3,
    /// The row of the instance (`ParticleInstance::index`) and its `user` value (`VfxPlayer::with_user`).
    pub instance: u32,
    /// The instance's `user` value.
    pub user: u32,
    /// `FrameCount` of the frame the GPU wrote it in.
    pub frame: u32,
    /// How many frames old it is on arrival.
    pub age: u32,
    /// The payload the hook passed to `emit_event`.
    pub payload: T,
}

/// Reads the typed-event rings that were read back and sends their new events as messages.
fn deliver_events<M: ParticleModule>(
    mut types: ResMut<ParticleTypes>,
    mirrors: Query<&BatchMirror>,
    frame: Res<FrameCount>,
    mut out: MessageWriter<ParticleEvent<M::Event>>,
) {
    let Some(Ok(mirror)) = types.readback.map(|e| mirrors.get(e)) else {
        return;
    };
    for a in types.arenas.values_mut() {
        if !a.def.is::<M>() {
            continue;
        }
        let Some(g) = &a.gpu else { continue };
        if !g.event_mirror {
            continue;
        }
        let Some(m) = mirror.part(a.key.id() ^ RING_SALT) else {
            continue;
        };
        if m.updates() == a.events.updates {
            continue;
        }
        let words = m.words();
        a.events.updates = m.updates();
        a.events.stats.readbacks += 1;
        let (_, capacity, rec) = g.buffers.event_ring();
        let (capacity, rec) = (capacity as usize, rec as usize);
        if rec <= crate::kernels::EVENT_HEADER_WORDS as usize || words.len() < 1 + capacity * rec {
            continue;
        }
        // Word 0 is the number of events ever written; the slots hold the newest ones (the last
        // writer of a slot wins, so a slot can hold an older event than the newest that mapped to
        // it: those are lost too). Pick the ones not seen yet, in order.
        let total = words[0];
        a.events.stats.written = u64::from(total);
        let mut fresh: Vec<(u32, usize)> = (0..capacity)
            .filter_map(|s| {
                let w = words[1 + s * rec];
                (w > a.events.next_seq && w <= total).then(|| (w - 1, s))
            })
            .collect();
        let lost = u64::from(total.saturating_sub(a.events.next_seq)) - fresh.len() as u64;
        a.events.next_seq = total;
        if fresh.is_empty() && lost == 0 {
            continue;
        }
        fresh.sort_unstable();
        a.events.stats.lost += lost;
        if lost > 0 && !a.warned_events {
            a.warned_events = true;
            warn!(
                "emitter type `{}`: {lost} typed events were lost (the ring of {capacity} wrapped \
                 before the CPU read it): raise `events(.., capacity = N)`",
                a.name
            );
        }
        for (_, s) in fresh {
            let r = &words[1 + s * rec..1 + (s + 1) * rec];
            let h = crate::kernels::EVENT_HEADER_WORDS as usize;
            let f = |i: usize| f32::from_bits(r[i]);
            let bytes: &[u8] = bytemuck::cast_slice(&r[h..]);
            let size = std::mem::size_of::<M::Event>();
            let payload: M::Event = bytemuck::pod_read_unaligned(&bytes[..size]);
            out.write(ParticleEvent {
                emitter: a.key,
                position: Vec3::new(f(4), f(5), f(6)),
                velocity: Vec3::new(f(8), f(9), f(10)),
                instance: r[2],
                user: r[3],
                frame: r[1],
                age: frame.0.wrapping_sub(r[1]),
                payload,
            });
            a.events.stats.delivered += 1;
        }
    }
}

pub(crate) fn tick(frame: Res<FrameCount>, mut types: ResMut<ParticleTypes>) {
    types.now = frame.0;
}

/// Creates the GPU side of each new type of module `M`.
fn init<M: ParticleModule>(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut types: ResMut<ParticleTypes>,
) {
    for a in types.arenas.values_mut() {
        if a.gpu.is_some() || !a.def.is::<M>() {
            continue;
        }
        let spec = BufferSpec {
            name: a.name.clone(),
            rows: a.rows_total,
            stride: a.stride,
            sort: a.def.sort,
            collision: a.def.collision,
            render: a.def.render.clone(),
            cull: a.def.bounds != Bounds::None,
            gpu_bounds: a.def.bounds.is_gpu(),
            event_capacity: a.def.event_capacity.unwrap_or(M::info().event_capacity),
            grid_cell: a.def.neighbors.unwrap_or(0.0),
        };
        let table_len = a.rows_total.min(16);
        let requests_len = 64;
        let (buffers, owned) = create_buffers::<M>(
            &mut commands,
            &mut gpu,
            &mut meshes,
            &spec,
            table_len,
            requests_len,
        );
        a.gpu = Some(ArenaGpu {
            buffers,
            sampler: None,
            owned,
            mirror: false,
            event_mirror: false,
            debug: Default::default(),
            table_len,
            requests_len,
        });
    }
}

/// A type with children writes death or collision events: gives its buffers an event buffer. A
/// type that someone reads gets its counters' mirror, and one that emits typed events the ring's.
fn ensure_events(mut commands: Commands, mut gpu: GpuAssets, mut types: ResMut<ParticleTypes>) {
    if types.readback.is_none() {
        types.readback = Some(
            commands
                .spawn((
                    BatchMirror::default(),
                    Name::new("prism_particles: readback (counters and typed events)"),
                ))
                .id(),
        );
    }
    // Which types are parents of which kind of child.
    let mut death: HashSet<EmitterType> = HashSet::default();
    let mut hit: HashSet<EmitterType> = HashSet::default();
    for a in types.arenas.values() {
        if let Some(p) = a.parent {
            match p.kind {
                EventKind::Death => death.insert(p.parent),
                EventKind::Collision => hit.insert(p.parent),
            };
        }
    }
    for a in types.arenas.values_mut() {
        let has_events = a.has_events();
        if a.wants_mirror()
            && let Some(g) = a.gpu.as_mut()
        {
            g.mirror = true;
        }
        if has_events && let Some(g) = a.gpu.as_mut() {
            g.event_mirror = true;
        }
        if let Some(g) = a.gpu.as_mut() {
            if death.contains(&a.key) {
                link_parent(&mut gpu, &mut g.buffers);
            }
            if hit.contains(&a.key) {
                link_hit_parent(
                    &mut gpu,
                    &mut g.buffers,
                    a.def.hit_capacity.unwrap_or(DEFAULT_HIT_CAPACITY),
                );
            }
            if a.def.module_info.on_collide
                && a.def.module_info.collide == ParticleCollide::Depth
                && a.def.collide_depth
            {
                link_hook_hits(
                    &mut gpu,
                    &mut g.buffers,
                    a.def.hit_capacity.unwrap_or(DEFAULT_HIT_CAPACITY),
                );
            }
        }
    }
}

/// Collision events per frame a parent keeps for its `on_collision_of` children, unless the
/// emitter says otherwise.
const DEFAULT_HIT_CAPACITY: u32 = 16_384;

/// Key bits of a type's typed-event ring in the batched readback (the counters use the type's id).
const RING_SALT: u64 = 0x7269_6e67_5f65_7674;

/// Key bits of a type's measured bounds in the batched readback.
const BOUNDS_SALT: u64 = 0x626f_756e_6473_6770;

/// Tells the batched readback what to copy this frame: for every type that is read, the counter
/// rows its dispatches cover (the type's row and the rows of the slices in use, rounded up to a
/// power of two so the staging buffer keeps its size) and its typed-event ring.
fn feed_readback(types: Res<ParticleTypes>, mut mirrors: Query<&mut BatchMirror>) {
    let Some(Ok(mut mirror)) = types.readback.map(|e| mirrors.get_mut(e)) else {
        return;
    };
    let mut parts: Vec<(u64, &GpuBuffer<u32>, std::ops::Range<u32>)> = Vec::new();
    for a in types.arenas.values() {
        let Some(g) = &a.gpu else { continue };
        if g.mirror {
            let rows = (a.hw + 1).next_power_of_two().min(a.rows_total + 1);
            parts.push((a.key.id(), g.buffers.counters(), 0..rows * c::STRIDE as u32));
        }
        if let Some(bounds) = g.buffers.bounds() {
            let rows = a.hw.max(1).next_power_of_two().min(a.rows_total);
            parts.push((a.key.id() ^ BOUNDS_SALT, bounds, 0..rows * 8));
        }
        if g.event_mirror {
            let (ring, capacity, words) = g.buffers.event_ring();
            parts.push((a.key.id() ^ RING_SALT, ring, 0..1 + capacity * words));
        }
    }
    parts.sort_by_key(|p| p.0);
    mirror.set_parts(parts);
}

/// Copies the counters read back into the arenas.
fn read_counters(
    mut types: ResMut<ParticleTypes>,
    mirrors: Query<&BatchMirror>,
    frame: Res<FrameCount>,
) {
    let Some(Ok(mirror)) = types.readback.map(|e| mirrors.get(e)) else {
        return;
    };
    for a in types.arenas.values_mut() {
        let Some(g) = &a.gpu else { continue };
        if g.buffers.bounds().is_some()
            && let Some(m) = mirror.part(a.key.id() ^ BOUNDS_SALT)
            && m.updates() != a.bounds_updates
        {
            a.bounds_words.clear();
            a.bounds_words.extend_from_slice(m.words());
            a.bounds_frame = m.frame();
            a.bounds_updates = m.updates();
        }
        if !g.mirror {
            continue;
        }
        let Some(m) = mirror.part(a.key.id()) else {
            continue;
        };
        if m.updates() == a.latest_updates {
            continue;
        }
        let v = m.words();
        a.latest.clear();
        a.latest.extend_from_slice(v);
        a.latest_frame = m.frame();
        a.latest_updates = m.updates();
        let dropped = v.get(c::DROPPED).copied().unwrap_or(0);
        if dropped > a.last_dropped_gpu {
            a.sign(frame.0);
        }
        a.last_dropped_gpu = dropped;
    }
}

/// Publishes [`ParticleDiagnostics`] and warns (once per episode) about a saturated type.
fn diagnostics(
    mut types: ResMut<ParticleTypes>,
    mut diag: ResMut<ParticleDiagnostics>,
    frame: Res<FrameCount>,
) {
    let ParticleTypes { arenas, order, .. } = &mut *types;
    diag.frame = frame.0;
    let mut out = Vec::with_capacity(order.len());
    for key in order.iter() {
        let Some(a) = arenas.get_mut(key) else {
            continue;
        };
        let counts = diag.counts.get(key).copied().unwrap_or(0);
        let saturated = a
            .last_sign
            .is_some_and(|f| frame.0.wrapping_sub(f) < SATURATED_FRAMES);
        if saturated && !a.warned {
            a.warned = true;
            warn!(
                "emitter type `{}` is saturated: {} instances refused, {} slices stolen, {} spawns \
                 found no free slot, {} emitted particles dropped (budget {} particles in {} \
                 slices): raise its `budget`/`capacity`, or lower what is played",
                a.name,
                a.refused,
                a.stolen,
                a.last_dropped_gpu,
                a.emits_dropped,
                a.rows_total * a.stride,
                a.rows_total
            );
        } else if !saturated {
            a.warned = false;
        }
        let instances = a
            .rows
            .iter()
            .filter(|r| r.state == RowState::Active && !r.emit)
            .count() as u32;
        let alive: u32 = (0..a.hw)
            .filter(|r| a.rows[*r as usize].state == RowState::Active)
            .filter_map(|r| a.row_alive(r))
            .sum();
        out.push(TypeDiagnostics {
            name: a.name.clone(),
            dispatches: counts,
            instances,
            culled: a.culled_rows,
            slices_total: a.rows_total,
            slices_used: a.slices_used(),
            slices_covered: a.hw,
            budget: a.rows_total * a.stride,
            alive,
            drawn: a.latest.get(c::ALIVE).copied().unwrap_or(0),
            refused: a.refused,
            stolen: a.stolen,
            dropped_spawns: a.last_dropped_gpu,
            emits: a.emitted,
            emits_dropped: a.emits_dropped,
            saturated,
        });
    }
    diag.types = out;
}

/// The per-frame schedule of a spawner set: how many particles each spawner asks for between the
/// previous and the current clock. `prev` is the previous clock (`-1` before the first step).
pub(crate) fn spawn_counts(
    spawns: &[Spawn],
    acc: &mut [f32],
    prev: f32,
    time: f32,
    moved: f32,
    scale: f32,
) -> Vec<u32> {
    let scale = scale.max(0.0);
    let mut out = Vec::with_capacity(spawns.len());
    for (i, s) in spawns.iter().enumerate() {
        // The part of (prev, time] inside the window.
        let (w0, w1) = s.window.unwrap_or((f32::NEG_INFINITY, f32::INFINITY));
        // The clock starts at 0: the first step covers (0, time], not (-1, time].
        let span = (time.min(w1) - prev.max(w0).max(0.0)).max(0.0);
        let n = match &s.kind {
            SpawnKind::Rate(r) => {
                acc[i] += r.max(0.0) * span * scale;
                take(&mut acc[i])
            }
            SpawnKind::PerMeter(m) => {
                if span > 0.0 {
                    acc[i] += m.max(0.0) * moved * scale;
                }
                take(&mut acc[i])
            }
            SpawnKind::Bursts(b) => b
                .iter()
                .filter(|(t, _)| *t > prev && *t <= time)
                .map(|(_, n)| scaled_burst(*n, scale))
                .sum(),
            SpawnKind::OnDeathOf { .. } | SpawnKind::OnCollisionOf { .. } => 0,
        };
        out.push(n);
    }
    out
}

/// A burst of `n` at `scale`: rounded, and at least one particle while the scale is above zero.
fn scaled_burst(n: u32, scale: f32) -> u32 {
    if (scale - 1.0).abs() < f32::EPSILON {
        return n;
    }
    if n == 0 || scale <= 0.0 {
        return 0;
    }
    ((n as f32 * scale).round() as u32).max(1)
}

fn take(acc: &mut f32) -> u32 {
    let n = acc.floor().max(0.0);
    *acc -= n;
    n as u32
}

/// Largest step the spawners catch up in one frame (a hitch does not become a flood).
const MAX_SPAWN_SPAN: f32 = 0.1;

/// Advances the instances of the types of module `M` by one frame and queues their dispatches.
#[allow(clippy::too_many_arguments)]
fn prepare<M: ParticleModule>(
    time: Res<Time>,
    frame_count: Res<FrameCount>,
    queue: Option<Res<GpuCommandQueue>>,
    modules: Res<Assets<M>>,
    mut types: ResMut<ParticleTypes>,
    mut gpu: GpuAssets,
    mut recipes: ResMut<ParticleRecipes>,
    mut jobs: ParticleJobs,
    cameras: Query<(&Frustum, &Camera, Option<&RenderLayers>)>,
    meshes: Res<Assets<Mesh>>,
    mut mesh_events: MessageReader<AssetEvent<Mesh>>,
    mut changed_meshes: Local<HashSet<AssetId<Mesh>>>,
    world: Res<ParticleWorldState>,
    debug: Res<crate::debug::DebugFrame>,
) {
    // Meshes that changed since the sampler tables were last built (read before the gate below,
    // so a change while the shaders load is not lost).
    for e in mesh_events.read() {
        if let AssetEvent::Added { id } | AssetEvent::Modified { id } = e {
            changed_meshes.insert(*id);
        }
    }
    // Commands from earlier frames still queued (shaders loading): don't stack another one.
    if queue.is_some_and(|q| !q.is_empty()) {
        return;
    }
    // The active cameras, with what they render: a type is seen by the ones that render a layer one
    // of its instances is on (the draw entity takes those layers, below).
    let active: Vec<(Frustum, RenderLayers)> = cameras
        .iter()
        .filter(|(_, c, _)| c.is_active)
        .map(|(f, _, l)| (*f, l.cloned().unwrap_or_default()))
        .collect();
    let dt_frame = time.delta_secs().min(1.0 / 30.0);
    let now = time.elapsed_secs();
    let keys: Vec<EmitterType> = types
        .arenas
        .iter()
        .filter(|(_, a)| a.def.is::<M>() && a.gpu.is_some())
        .map(|(k, _)| *k)
        .collect();
    for key in keys {
        // The parent's buffers (for the events phase), cloned before borrowing the child.
        let parent_link = types.arenas.get(&key).and_then(|a| {
            let p = a.parent?;
            let pg = types.arenas.get(&p.parent)?.gpu.as_ref()?;
            let b = &pg.buffers;
            match p.kind {
                EventKind::Death => b.has_children().then(|| ParentLink {
                    per_event: p.per_event,
                    slot: p.slot,
                    kind: p.kind,
                    counters: b.counters().clone(),
                    events: b.events_buffer().clone(),
                    event_capacity: b.event_capacity(),
                }),
                EventKind::Collision => b.has_hit_children().then(|| ParentLink {
                    per_event: p.per_event,
                    slot: p.slot,
                    kind: p.kind,
                    counters: b.counters().clone(),
                    events: b.hits_buffer().clone(),
                    event_capacity: b.hit_capacity(),
                }),
            }
        });
        let Some(a) = types.arenas.get_mut(&key) else {
            continue;
        };
        let Some(module) = modules.get(a.def.module.id().typed::<M>()) else {
            continue;
        };
        // The layers the instances are on; the draw entity follows, and so do the cameras that
        // count as seeing the type.
        let layers = a.instance_layers();
        if layers != a.draw_layers {
            if let Some(draw) = a.gpu.as_ref().and_then(|g| g.buffers.draw_entity()) {
                jobs.set_layers(draw, layers.clone());
            }
            a.draw_layers = layers.clone();
        }
        let frusta: Vec<Frustum> = active
            .iter()
            .filter(|(_, l)| l.intersects(&layers))
            .map(|(f, _)| *f)
            .collect();
        let params = module.params();
        let handles = module.mesh_sampler_handles();
        if !handles.is_empty()
            && let Some(g) = a.gpu.as_mut()
        {
            upload_samplers(g, &handles, &meshes, &changed_meshes, &mut gpu, &a.name);
        }
        a.step(&frusta, dt_frame, now, frame_count.0, &mut gpu);
        let Some(g) = a.gpu.as_ref() else { continue };
        let textures: Vec<AssetId<Image>> =
            module.texture_handles().iter().map(Handle::id).collect();
        let step = TypeStep {
            key,
            textures,
            param_binds: a.def.param_binds.clone(),
            n_rows: a.hw,
            n_spawn: a.requests.iter().map(|r| r.count).sum(),
            n_requests: a.requests.len() as u32,
            frame: a.frame,
            seed: a.def.seed,
            stride: a.stride,
            cap: a.cap,
            dt: dt_frame,
            collision: a.def.collision,
            stats: a.def.stats,
            cull: a.def.bounds != Bounds::None,
            views: frusta.len() as u32,
            grid_ordered: a.def.neighbors_ordered,
            parent: parent_link,
            main_frame: frame_count.0,
            collide_mask: a.def.collide_layers.0,
            field_mask: a.def.field_layers.0,
            depth_on: a.def.collide_depth,
            colliders_on: a.def.collide_colliders,
            events_on: a.has_events(),
            world: world.world,
            debug: debug.0,
        };
        queue_type::<M>(&mut recipes, &g.buffers, params, &step, &mut jobs);
    }
    changed_meshes.clear();
}

/// The meshes a type's triangle table was built from, and which of them were loaded then.
struct SamplerState {
    ids: Vec<AssetId<Mesh>>,
    /// The mesh had a surface to sample when the table was built (or was warned about).
    done: Vec<bool>,
}

/// Builds the type's triangle table from the module's `#[mesh_sampler]` meshes once they are loaded
/// (a mesh that has not arrived is a one-triangle dummy, and the table is built again when it does),
/// and again whenever one of them changes.
fn upload_samplers(
    g: &mut ArenaGpu,
    handles: &[Handle<Mesh>],
    meshes: &Assets<Mesh>,
    changed: &HashSet<AssetId<Mesh>>,
    gpu: &mut GpuAssets,
    name: &str,
) {
    let ids: Vec<AssetId<Mesh>> = handles.iter().map(Handle::id).collect();
    let stale = match &g.sampler {
        None => true,
        Some(s) => {
            s.ids != ids
                || ids.iter().any(|i| changed.contains(i))
                || ids
                    .iter()
                    .zip(&s.done)
                    .any(|(i, done)| !done && meshes.contains(*i))
        }
    };
    if !stale {
        return;
    }
    let mut done = vec![false; ids.len()];
    let tables: Vec<Option<Vec<Vec4>>> = ids
        .iter()
        .enumerate()
        .map(|(k, id)| {
            // Not loaded yet: the dummy stays, and this runs again when it arrives.
            let mesh = meshes.get(*id)?;
            done[k] = true;
            let table = crate::mesh_surface::triangle_table(mesh);
            let first_time = g.sampler.as_ref().is_none_or(|s| s.ids != ids);
            if table.is_none() && first_time {
                warn!(
                    "emitter type `{name}`: the `#[mesh_sampler]` mesh {k} has no surface to sample \
                     (it needs a triangle list with Float32x3 positions in the main world and some \
                     area)"
                );
            }
            table
        })
        .collect();
    if done.iter().all(|d| !d) {
        // Nothing has arrived: the dummy table stays.
        if g.sampler.is_none() {
            g.sampler = Some(SamplerState { ids, done });
        }
        return;
    }
    let table = crate::mesh_surface::combined_table(&tables);
    let surface = &g.buffers.surface;
    gpu.resize(surface, table.len() as u64);
    gpu.write_range(surface, 0, &table);
    g.sampler = Some(SamplerState { ids, done });
}

impl Arena {
    /// The union of the layers of the instances that are drawn (an owner's rows, visible). The
    /// type's last layers while there are none, so a quiet type does not flicker between layers.
    fn instance_layers(&self) -> RenderLayers {
        let mut layers: Option<RenderLayers> = None;
        for r in &self.rows {
            if r.state == RowState::Active && !r.emit && r.input.visible {
                layers = Some(match layers {
                    Some(l) => l.union(&r.input.layers),
                    None => r.input.layers.clone(),
                });
            }
        }
        layers.unwrap_or_else(|| self.draw_layers.clone())
    }

    /// One CPU frame: frees released rows, runs the spawners, the emits and the culling, builds
    /// the requests and uploads the table and the requests.
    fn step(
        &mut self,
        frusta: &[Frustum],
        dt_frame: f32,
        now: f32,
        frame_count: u32,
        gpu: &mut GpuAssets,
    ) {
        self.frame = self.frame.wrapping_add(1);
        // Rows released two frames ago had their slice cleared by the frame after: free them now.
        for (i, r) in self.rows.iter_mut().enumerate() {
            if r.state == RowState::Cleared {
                r.state = RowState::Free;
                self.free.insert(i as u32);
            }
        }
        // A free row has been cleared (its release frame ran), so the dispatches can stop short of
        // the free rows on top.
        while self.hw > 0 && self.rows[self.hw as usize - 1].state == RowState::Free {
            self.hw -= 1;
        }
        // Emits: the slices they spawn into.
        if !self.emits.is_empty() && self.emit_rows.is_empty() {
            let wanted = self.def.emit_slices.min(self.rows_total);
            for _ in 0..wanted {
                let Some(row) = self.alloc() else { break };
                let input = InstanceInput {
                    spawning: false,
                    seed: 0xe317 ^ row,
                    ..default()
                };
                self.init_row(row, input, true);
                self.emit_rows.push(row);
            }
            if self.emit_rows.is_empty() {
                // Every slice is taken by instances: the emits cannot go anywhere.
                let lost: u64 = self.emits.iter().map(|e| u64::from(e.count)).sum();
                self.emits_dropped += lost;
                self.sign(frame_count);
                self.emits.clear();
            }
        }
        for &row in &self.emit_rows {
            let r = &mut self.rows[row as usize];
            r.input.time = now;
            r.input.dt = dt_frame;
            r.input.visible = true;
        }

        self.requests.clear();
        self.culled_rows = 0;
        let mut first = 0u32;
        let hw = self.hw as usize;
        if self.table.len() < hw {
            self.table.resize(hw, ParticleInstance::default());
        }
        let max_life = self.def.max_lifetime;
        let bounds = self.def.bounds;
        let simulate_culled = self.def.simulate_when_culled;
        for i in 0..hw {
            let state = self.rows[i].state;
            let measured = self.measured(i as u32);
            let t = &mut self.table[i];
            t.index = i as u32;
            match state {
                RowState::Free | RowState::Cleared => {
                    t.flags = 0;
                    continue;
                }
                RowState::Releasing => {
                    // One more frame with the slice cleared.
                    t.flags = ACTIVE | RESET;
                    self.rows[i].state = RowState::Cleared;
                    continue;
                }
                RowState::Active => {}
            }
            let r = &mut self.rows[i];
            r.frames = r.frames.wrapping_add(1);
            if r.frames == 1 {
                r.first_frame = frame_count;
            }
            let inp = r.input.clone();
            // A hot reload may have changed the number of spawners.
            if r.acc.len() != self.def.spawns.len() {
                r.acc.resize(self.def.spawns.len(), 0.0);
            }
            let pos = inp.world_from_local.w_axis.truncate();
            // Spawn schedule (from the clock the owner gave).
            if inp.time < r.prev_time {
                r.prev_time = -1.0;
                r.acc.iter_mut().for_each(|a| *a = 0.0);
            }
            let reset = r.reset;
            // Culling (and the sphere the GPU culls each view with).
            let mut culled = false;
            let mut sphere_bounds = Vec4::new(0.0, 0.0, 0.0, -1.0);
            if !r.emit
                && let Bounds::Gpu { margin } = bounds
            {
                // The GPU's box (as old as the readback is), plus where the instance is now (new
                // spawns), grown by the top speed times the age of the reading.
                match measured {
                    Measured::Unknown => {}
                    m => {
                        let age = frame_count.wrapping_sub(self.bounds_frame).min(60) as f32 + 1.0;
                        let (lo, hi, speed) = match m {
                            Measured::Box { lo, hi, speed } => (lo.min(pos), hi.max(pos), speed),
                            _ => (pos, pos, 0.0),
                        };
                        let sphere = Sphere {
                            center: Vec3A::from((lo + hi) * 0.5),
                            radius: (hi - lo).length() * 0.5 + margin + speed * age * dt_frame,
                        };
                        sphere_bounds = Vec4::new(
                            sphere.center.x,
                            sphere.center.y,
                            sphere.center.z,
                            sphere.radius,
                        );
                        culled = !frusta.is_empty()
                            && !frusta.iter().any(|f| f.intersects_sphere(&sphere, true));
                    }
                }
            } else if !r.emit && bounds != Bounds::None {
                let life = max_life.unwrap_or(1.0);
                r.path.push_back((now, pos));
                while r.path.len() > 2 && (now - r.path[0].0 > life || r.path.len() > 256) {
                    r.path.pop_front();
                }
                let (mut lo, mut hi) = (pos, pos);
                for (_, p) in &r.path {
                    lo = lo.min(*p);
                    hi = hi.max(*p);
                }
                let reach = match bounds {
                    Bounds::Radius(rad) => rad,
                    Bounds::Speed(s) => s * life,
                    Bounds::None | Bounds::Gpu { .. } => 0.0,
                };
                let sphere = Sphere {
                    center: Vec3A::from((lo + hi) * 0.5),
                    radius: (hi - lo).length() * 0.5 + reach,
                };
                sphere_bounds = Vec4::new(
                    sphere.center.x,
                    sphere.center.y,
                    sphere.center.z,
                    sphere.radius,
                );
                culled = !frusta.is_empty()
                    && !frusta.iter().any(|f| f.intersects_sphere(&sphere, true));
            }
            r.culled = culled;
            if culled && !r.emit {
                self.culled_rows += 1;
            }
            let paused = inp.paused;
            let skip = !reset && !r.emit && (paused || (culled && !simulate_culled));
            let mut flags = ACTIVE;
            if reset {
                flags |= RESET;
            }
            if skip {
                flags |= SKIP;
            }
            if inp.visible && !culled {
                flags |= VISIBLE;
            }
            // Spawns.
            if !skip && !r.emit {
                let moved = if r.have_prev {
                    pos.distance(r.prev_matrix.w_axis.truncate())
                } else {
                    0.0
                };
                let mut counts: Vec<u32> = Vec::new();
                if inp.spawning {
                    let prev = r.prev_time.max(inp.time - MAX_SPAWN_SPAN);
                    counts = spawn_counts(
                        &self.def.spawns,
                        &mut r.acc,
                        prev,
                        inp.time,
                        moved,
                        inp.spawn_scale,
                    );
                    counts.push(std::mem::take(&mut r.pending_extra));
                }
                for n in counts {
                    if n == 0 {
                        continue;
                    }
                    let nf = n as f32;
                    self.requests.push(SpawnRequest::new(
                        pos,
                        first,
                        Vec3::Y,
                        n,
                        i as u32,
                        inp.user,
                        0.5 / nf,
                        1.0 - 0.5 / nf,
                        r.spawned_total as u32,
                    ));
                    first += n;
                    r.spawned_total += u64::from(n);
                    r.last_spawn_frame = frame_count;
                }
            }
            if !skip {
                r.prev_time = inp.time;
            }
            r.history.push_back((frame_count, r.spawned_total));
            if r.history.len() > 240 {
                r.history.pop_front();
            }
            let prev_matrix = if r.have_prev {
                r.prev_matrix
            } else {
                inp.world_from_local
            };
            r.prev_matrix = inp.world_from_local;
            r.have_prev = true;
            r.reset = false;
            *t = ParticleInstance::new(
                inp.world_from_local,
                prev_matrix,
                inp.params,
                UVec4::from_array(r.child_links),
                inp.time,
                if skip { 0.0 } else { inp.dt },
                r.frames,
                inp.seed,
                flags,
                inp.user,
                i as u32,
                0,
                sphere_bounds,
            );
        }
        // Emits become requests on the emit slices (balanced by what each already took).
        if !self.emit_rows.is_empty() {
            let emits = std::mem::take(&mut self.emits);
            for e in emits {
                let row = *self
                    .emit_rows
                    .iter()
                    .min_by_key(|r| self.rows[**r as usize].emit_load)
                    .unwrap_or(&self.emit_rows[0]);
                self.rows[row as usize].emit_load += u64::from(e.count);
                let r = &mut self.rows[row as usize];
                self.requests.push(SpawnRequest::new(
                    e.position,
                    first,
                    e.normal,
                    e.count,
                    row,
                    e.user,
                    0.0,
                    1.0,
                    r.spawned_total as u32,
                ));
                first = first.saturating_add(e.count);
                self.emitted += 1;
                r.spawned_total += u64::from(e.count);
                r.last_spawn_frame = frame_count;
            }
        }
        self.upload(gpu);
    }

    fn upload(&mut self, gpu: &mut GpuAssets) {
        let Some(g) = self.gpu.as_mut() else { return };
        let hw = self.hw.max(1);
        if hw > g.table_len {
            let len = hw.next_power_of_two().min(self.rows_total).max(hw);
            gpu.resize(&g.buffers.instances, u64::from(len));
            g.table_len = len;
        }
        if self.hw > 0 {
            let n = (self.hw as usize).min(self.table.len());
            gpu.write_range(&g.buffers.instances, 0, &self.table[..n]);
        }
        let n = self.requests.len() as u32;
        if n > 0 {
            if n > g.requests_len {
                let len = n.next_power_of_two();
                gpu.resize(&g.buffers.requests, u64::from(len));
                g.requests_len = len;
            }
            gpu.write_range(&g.buffers.requests, 0, &self.requests);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::slice_stride;
    use bevy::math::Vec4;
    use prism_gpu::GpuLayout;

    /// Like `run`, with a spawn scale.
    fn run_scaled(spawns: &[Spawn], steps: u32, dt: f32, scale: f32) -> Vec<u32> {
        let mut acc = vec![0.0; spawns.len()];
        let mut total = vec![0u32; spawns.len()];
        let mut prev = -1.0f32;
        let mut t = 0.0f32;
        for _ in 0..steps {
            t += dt;
            let n = spawn_counts(
                spawns,
                &mut acc,
                prev.max(t - MAX_SPAWN_SPAN),
                t,
                0.0,
                scale,
            );
            for (a, b) in total.iter_mut().zip(n) {
                *a += b;
            }
            prev = t;
        }
        total
    }

    #[test]
    fn the_spawn_scale_scales_rates_and_bursts_but_never_to_nothing() {
        let spawns = [
            Spawn::rate(400.0),
            Spawn::bursts([(0.0, 100), (0.5, 1)]),
            Spawn::on_death_of("p", 5),
        ];
        let full = run_scaled(&spawns, 60, 1.0 / 60.0, 1.0);
        assert!((399..=400).contains(&full[0]), "{full:?}");
        let quarter = run_scaled(&spawns, 60, 1.0 / 60.0, 0.25);
        assert!(
            (99..=100).contains(&quarter[0]),
            "a quarter of 400/s: {quarter:?}"
        );
        // 100 -> 25 and the lone particle of the second burst stays one.
        assert_eq!(quarter[1], 25 + 1, "{quarter:?}");
        assert_eq!(quarter[2], 0);
        let off = run_scaled(&spawns, 60, 1.0 / 60.0, 0.0);
        assert_eq!(off, vec![0, 0, 0]);
        let more = run_scaled(&spawns, 60, 1.0 / 60.0, 1.5);
        assert_eq!(more[1], 150 + 2, "{more:?}");
    }

    /// Steps the spawners the way an instance does: `prev` is the previous clock.
    fn run(spawns: &[Spawn], steps: u32, dt: f32, moved: f32) -> Vec<u32> {
        // The arena starts an instance with the previous clock at -1.
        let mut acc = vec![0.0; spawns.len()];
        let mut total = vec![0u32; spawns.len()];
        let mut prev = -1.0f32;
        let mut t = 0.0f32;
        for _ in 0..steps {
            t += dt;
            let n = spawn_counts(
                spawns,
                &mut acc,
                prev.max(t - MAX_SPAWN_SPAN),
                t,
                moved,
                1.0,
            );
            for (a, b) in total.iter_mut().zip(n) {
                *a += b;
            }
            prev = t;
        }
        total
    }

    #[test]
    fn a_rate_is_rate_times_time_to_the_particle() {
        // 400/s for 10 s at 60 Hz: 4000 (the accumulator carries the fraction).
        let n = run(&[Spawn::rate(400.0)], 600, 1.0 / 60.0, 0.0);
        assert!((3999..=4000).contains(&n[0]), "{n:?}");
        // A window cuts it: 120/s between 0.05 s and 0.6 s = 66.
        let n = run(
            &[Spawn::rate(120.0).window(0.05, 0.6)],
            120,
            1.0 / 60.0,
            0.0,
        );
        assert!((65..=66).contains(&n[0]), "{n:?}");
    }

    #[test]
    fn bursts_fire_once_and_spawners_add_up() {
        let spawns = [
            Spawn::bursts([(0.0, 200), (0.4, 80)]),
            Spawn::rate(60.0),
            Spawn::on_death_of("parent", 5),
        ];
        let n = run(&spawns, 60, 1.0 / 60.0, 0.0);
        // The first burst fires on the first step (clock 1/60 > 0), the second at 0.4 s.
        assert_eq!(n[0], 280);
        assert!((59..=60).contains(&n[1]), "{n:?}");
        // A sub-emitter spawns nothing from the CPU.
        assert_eq!(n[2], 0);
        // Added up: what the instance asks for in total.
        assert!(n.iter().sum::<u32>() >= 339);
    }

    #[test]
    fn per_meter_follows_the_distance() {
        // 10 per meter, 0.1 m per step, 30 steps: 3 m, 30 particles.
        let n = run(&[Spawn::per_meter(10.0)], 30, 1.0 / 60.0, 0.1);
        assert!((29..=30).contains(&n[0]), "{n:?}");
        // Standing still spawns nothing.
        assert_eq!(run(&[Spawn::per_meter(10.0)], 30, 1.0 / 60.0, 0.0)[0], 0);
    }

    #[test]
    fn spawn_ends_are_known_when_they_exist() {
        assert_eq!(Spawn::burst_at(0.4, 3).ends_at(), Some(0.4));
        assert_eq!(Spawn::rate(1.0).window(0.1, 2.0).ends_at(), Some(2.0));
        assert_eq!(Spawn::rate(1.0).ends_at(), None);
        assert_eq!(Spawn::per_meter(1.0).ends_at(), None);
    }

    #[test]
    fn slices_are_aligned_to_the_workgroup() {
        // Below 256 a power of two (a workgroup holds whole slices), above a multiple of 256.
        for (cap, stride) in [
            (1, 16),
            (16, 16),
            (17, 32),
            (64, 64),
            (100, 128),
            (256, 256),
            (257, 512),
            (2000, 2048),
            (1_048_576, 1_048_576),
        ] {
            assert_eq!(slice_stride(cap), stride, "capacity {cap}");
            assert!(256 % stride == 0 || stride % 256 == 0);
        }
    }

    #[test]
    fn the_instance_row_is_256_bytes() {
        // The CPU table, the WGSL struct and the kernels agree on this.
        assert_eq!(<ParticleInstance as GpuLayout>::SIZE, 256);
        assert_eq!(<SpawnRequest as GpuLayout>::SIZE, 64);
        assert_eq!(std::mem::size_of::<ParticleInstance>(), 256);
        let _ = Vec4::ZERO;
    }
}
