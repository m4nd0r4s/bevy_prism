//! [`Emitter`]: the definition of an emitter type (a module, how it spawns, how big its arena is,
//! how it is drawn), the [`Spawn`] schedules, and the [`EmitterType`] handle that
//! `VfxCommands::emit` targets.
//!
//! An emitter **type** owns one arena (one hot buffer, one cold buffer, one free list; see
//! [`crate::arena`]); its **instances** are slices of it. All the instances of a type are
//! simulated, compacted, sorted and drawn with one dispatch per stage.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::{Bounds, BudgetPolicy, Emitter, EmitterType, Spawn, prelude::*};
//! # #[derive(ParticleModule, Asset, TypePath, Clone)]
//! # #[particles(shader = "vfx/sparks.wesl", capacity = 64)]
//! # struct Sparks { #[param] gravity: f32 }
//!
//! // A named handle, usable from anywhere (`vfx.emit(&IMPACT_SPARKS, ..)`).
//! static IMPACT_SPARKS: EmitterType = EmitterType::new("impact_sparks");
//!
//! fn setup(mut types: ResMut<ParticleTypes>, mut modules: ResMut<Assets<Sparks>>) {
//!     let emitter = Emitter::new(modules.add(Sparks { gravity: 9.8 }))
//!         .capacity(64)                       // particles per instance (a slice)
//!         .budget(16_384)                     // particles in the whole arena
//!         .emit_slices(4)                     // slices that VfxCommands::emit spawns into
//!         .on_budget_full(BudgetPolicy::Steal)
//!         .spawn(Spawn::bursts([(0.0, 24)]))  // for instances (a VfxPlayer)
//!         .max_lifetime(1.2)                  // bounded: Finished needs no readback
//!         .bounds(Bounds::speed(12.0));       // culling: speed x lifetime
//!     types.define(&IMPACT_SPARKS, emitter).unwrap();
//! }
//! ```

use std::any::TypeId;

use bevy::asset::UntypedHandle;
use bevy::prelude::*;

use crate::layout::{ParticleLayout, Role};
use crate::module::ParticleModule;
use crate::pool::{ParticleCollision, ParticleSort};
use crate::render::ParticleRender;
use crate::world::ParticleLayers;

/// A handle to an emitter type: what `VfxCommands::emit` and `VfxPlayer` sets name. A `const`
/// hash of a name, so it can be a `static` and be used before (or without) a resource holding it.
///
/// Two types with the same name are the same type: [`ParticleTypes::define`](crate::ParticleTypes::define)
/// refuses to define a name twice.
#[derive(Clone, Copy, Debug)]
pub struct EmitterType {
    id: u64,
    name: &'static str,
}

impl EmitterType {
    /// The type named `name`.
    pub const fn new(name: &'static str) -> Self {
        let bytes = name.as_bytes();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut i = 0;
        while i < bytes.len() {
            h ^= bytes[i] as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
            i += 1;
        }
        Self { id: h, name }
    }

    /// A type derived from another key and a name (the emitters of a `VfxPlayer` set, the private
    /// type of a `ParticleEffect`). Not nameable from code, so it never clashes with a
    /// [`EmitterType::new`] one.
    pub fn derived(key: u64, name: &str) -> Self {
        let mut h: u64 = 0x9e37_79b9_7f4a_7c15 ^ key;
        for b in name.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        Self { id: h, name: "" }
    }

    /// The hash that identifies the type.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The name given to [`EmitterType::new`] (empty for a derived type).
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl PartialEq for EmitterType {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for EmitterType {}

impl std::hash::Hash for EmitterType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// When and how many particles an instance spawns. Several spawners of one emitter **add up**.
///
/// ```
/// use prism_particles::Spawn;
/// let _ = [
///     Spawn::rate(400.0),                          // per second, for as long as the instance runs
///     Spawn::rate(120.0).window(0.05, 0.6),        // only between 0.05 s and 0.6 s
///     Spawn::bursts([(0.0, 200), (0.4, 80)]),      // (time, count)
///     Spawn::per_meter(30.0),                      // follows the instance's motion
///     Spawn::on_death_of("rockets", 160),          // a sub-emitter, by name inside a set
///     Spawn::on_collision_of("rain", 2),           // splashes where the rain hits something
/// ];
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub(crate) kind: SpawnKind,
    pub(crate) window: Option<(f32, f32)>,
}

/// The kinds of [`Spawn`].
#[derive(Clone, Debug, PartialEq)]
pub enum SpawnKind {
    /// `n` per second.
    Rate(f32),
    /// `(time, count)` pairs: `count` particles when the instance's clock reaches `time`.
    Bursts(Vec<(f32, u32)>),
    /// `n` per meter the instance moves (from its previous transform to its current one).
    PerMeter(f32),
    /// `per_death` children per death of a particle of the emitter named `parent` (in the same
    /// set), in the same frame.
    OnDeathOf {
        /// Name of the parent emitter inside its `EmitterSet`.
        parent: String,
        /// Children per parent death.
        per_death: u32,
    },
    /// `per_hit` children per collision of a particle of the emitter named `parent` (in the same
    /// set) with an analytic collider or the scene depth, where it hit.
    OnCollisionOf {
        /// Name of the parent emitter inside its `EmitterSet`.
        parent: String,
        /// Children per parent collision.
        per_hit: u32,
    },
}

impl Spawn {
    /// `per_second` particles per second.
    pub fn rate(per_second: f32) -> Self {
        Self {
            kind: SpawnKind::Rate(per_second),
            window: None,
        }
    }

    /// `(time, count)` bursts at the instance's clock.
    pub fn bursts(bursts: impl IntoIterator<Item = (f32, u32)>) -> Self {
        let mut v: Vec<(f32, u32)> = bursts.into_iter().collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            kind: SpawnKind::Bursts(v),
            window: None,
        }
    }

    /// `count` particles at once, when the instance starts.
    pub fn burst(count: u32) -> Self {
        Self::bursts([(0.0, count)])
    }

    /// `count` particles at `time`.
    pub fn burst_at(time: f32, count: u32) -> Self {
        Self::bursts([(time, count)])
    }

    /// `per_meter` particles per meter the instance travels, laid along the segment between its
    /// previous and current position (`SpawnInput.spawn_t`): tyre smoke, a trail.
    pub fn per_meter(per_meter: f32) -> Self {
        Self {
            kind: SpawnKind::PerMeter(per_meter),
            window: None,
        }
    }

    /// A sub-emitter: `per_death` particles spawn where each particle of the emitter named
    /// `parent` (in the same `EmitterSet`) dies, in the same frame.
    pub fn on_death_of(parent: impl Into<String>, per_death: u32) -> Self {
        Self {
            kind: SpawnKind::OnDeathOf {
                parent: parent.into(),
                per_death,
            },
            window: None,
        }
    }

    /// A sub-emitter: `per_hit` particles spawn where each particle of the emitter named `parent`
    /// (in the same `EmitterSet`) hits something: an analytic collider (`collide = Colliders`;
    /// spawned in the same frame) or the scene depth (`collide = Depth`; the frame after). A
    /// collision slower than the parent's `ParticleCollision::event_speed` is a resting contact and
    /// spawns nothing. The child's `spawn()` reads the parent in `in.parent` and the surface normal
    /// in `in.emit_normal`; `in.emit_position` is where it hit.
    pub fn on_collision_of(parent: impl Into<String>, per_hit: u32) -> Self {
        Self {
            kind: SpawnKind::OnCollisionOf {
                parent: parent.into(),
                per_hit,
            },
            window: None,
        }
    }

    /// Restricts a rate or per-meter spawner to `[start, end)` seconds of the instance's clock.
    pub fn window(mut self, start: f32, end: f32) -> Self {
        self.window = Some((start, end));
        self
    }

    /// The kind.
    pub fn kind(&self) -> &SpawnKind {
        &self.kind
    }

    /// The `(start, end)` window of a rate or per-meter spawner, if it has one.
    pub fn window_range(&self) -> Option<(f32, f32)> {
        self.window
    }

    /// The instance time at which this spawner stops, if it ends (a window's end, the last
    /// burst); `None` if it runs for as long as the instance does.
    pub fn ends_at(&self) -> Option<f32> {
        match (&self.kind, self.window) {
            (SpawnKind::Bursts(b), _) => b.last().map(|(t, _)| *t),
            (SpawnKind::Rate(_) | SpawnKind::PerMeter(_), Some((_, end))) => Some(end),
            _ => None,
        }
    }
}

/// What happens when an instance needs a slice and the arena has none free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BudgetPolicy {
    /// The new instance does not start (a `VfxPlayer` goes straight to `Finished`). The default:
    /// it never makes something that is playing vanish.
    #[default]
    Skip,
    /// The oldest running instance loses its slice (and its particles) to the new one.
    Steal,
}

/// The bounds of an instance's particles, for frustum culling. Particles live in world space, so
/// the bounds are a sphere around where the instance has been in the last `max_lifetime` seconds,
/// grown by the radius particles can reach from there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Bounds {
    /// Never culled (the default).
    #[default]
    None,
    /// Declared: particles stay within `radius` meters of the instance's path.
    Radius(f32),
    /// Estimated: particles move at most `speed` m/s for at most the emitter's `max_lifetime`
    /// (the radius is `speed * max_lifetime`).
    Speed(f32),
    /// **Measured on the GPU**: a reduction over the instance's live particles gives their world
    /// AABB and their top speed every frame, and the CPU reads it back with the readback's
    /// latency (about two frames). The culling sphere is that box, plus the instance's position
    /// (where it is about to spawn), grown by `margin` meters and by the top speed times the age
    /// of the reading, so a particle that moved since cannot be missed. Nothing to declare and
    /// never too loose or too tight; it costs two small dispatches per frame. While no reading has
    /// arrived the instance is not culled.
    Gpu {
        /// Extra meters around the measured box (how far a new particle can spawn from the
        /// instance's position).
        margin: f32,
    },
}

impl Bounds {
    /// Declared radius, in meters.
    pub fn radius(radius: f32) -> Self {
        Self::Radius(radius)
    }

    /// Estimated from the fastest particle's speed (m/s) times the emitter's `max_lifetime`.
    pub fn speed(speed: f32) -> Self {
        Self::Speed(speed)
    }

    /// Measured on the GPU (see [`Bounds::Gpu`]); `margin` meters of slack around the box for new
    /// spawns.
    pub fn gpu(margin: f32) -> Self {
        Self::Gpu { margin }
    }

    /// Is it [`Bounds::Gpu`]?
    pub fn is_gpu(&self) -> bool {
        matches!(self, Self::Gpu { .. })
    }
}

/// A source of collision of an emitter type (see [`Emitter::collide`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collide {
    /// The scene depth of each camera (needs `collide = Depth` in the module).
    Depth,
    /// The analytic [`ParticleCollider`](crate::ParticleCollider)s (needs `collide = Colliders` in
    /// the module).
    Colliders,
}

/// The definition of an emitter type. Build it with [`Emitter::new`], register it with
/// [`ParticleTypes::define`](crate::ParticleTypes::define) (a named type) or put it in a
/// `VfxPlayer`'s `EmitterSet`.
#[derive(Clone, Debug)]
pub struct Emitter {
    pub(crate) module: UntypedHandle,
    pub(crate) type_id: TypeId,
    pub(crate) module_name: &'static str,
    /// The roles of the module's layout (checked against the renderer when the type is defined).
    pub(crate) layout_name: &'static str,
    pub(crate) layout_roles: Vec<Role>,
    /// `collide = Depth` on the module.
    pub(crate) module_collides: bool,
    pub(crate) default_capacity: u32,
    pub(crate) spawns: Vec<Spawn>,
    pub(crate) capacity: Option<u32>,
    pub(crate) budget: Option<u32>,
    pub(crate) emit_slices: u32,
    pub(crate) policy: BudgetPolicy,
    pub(crate) render: Option<ParticleRender>,
    pub(crate) sort: ParticleSort,
    pub(crate) collision: ParticleCollision,
    pub(crate) stats: bool,
    pub(crate) seed: u32,
    pub(crate) max_lifetime: Option<f32>,
    pub(crate) bounds: Bounds,
    pub(crate) simulate_when_culled: bool,
    pub(crate) max_emits_per_frame: u32,
    /// What the module was compiled with (checked against the emitter's settings).
    pub(crate) module_info: crate::module::ParticleInfo,
    pub(crate) event_name: &'static str,
    pub(crate) collide_depth: bool,
    pub(crate) collide_colliders: bool,
    /// What `collide(..)` asked for, to check against the module.
    pub(crate) collide_requested: Vec<Collide>,
    pub(crate) collide_layers: ParticleLayers,
    pub(crate) field_layers: ParticleLayers,
    /// The module's event types this emitter forwards (`None`: all of them).
    pub(crate) events: Option<Vec<String>>,
    pub(crate) event_capacity: Option<u32>,
    pub(crate) hit_capacity: Option<u32>,
    pub(crate) neighbors: Option<f32>,
    /// Per-instance `#[param]` binds: `(field, first float of the instance parameters, components)`.
    pub(crate) param_binds: Vec<(String, u32, u32)>,
    /// Sort each grid cell's items by slot (a deterministic walk).
    pub(crate) neighbors_ordered: bool,
}

impl Emitter {
    /// An emitter of the module `module` (a type registered with `add_vfx_module::<M>()` or
    /// `add_particle_module::<M>()`). Without more calls it is one slice of the module's
    /// `capacity`, no spawners (instances spawn only what their owner asks for, or what
    /// `VfxCommands::emit` sends), not drawn.
    pub fn new<M: ParticleModule>(module: Handle<M>) -> Self {
        Self {
            module: module.untyped(),
            type_id: TypeId::of::<M>(),
            module_name: M::NAME,
            layout_name: <M::Layout as ParticleLayout>::NAME,
            module_collides: M::info().collide == crate::module::ParticleCollide::Depth,
            layout_roles: <M::Layout as ParticleLayout>::desc()
                .fields
                .iter()
                .map(|f| f.role)
                .collect(),
            default_capacity: M::info().capacity,
            spawns: Vec::new(),
            capacity: None,
            budget: None,
            emit_slices: 1,
            policy: BudgetPolicy::Skip,
            render: None,
            sort: ParticleSort::None,
            collision: ParticleCollision::default(),
            stats: false,
            seed: 0x5eed_u32,
            max_lifetime: None,
            bounds: Bounds::None,
            simulate_when_culled: true,
            max_emits_per_frame: 8192,
            module_info: M::info(),
            event_name: M::EVENT_NAME,
            collide_depth: true,
            collide_colliders: true,
            collide_requested: Vec::new(),
            collide_layers: ParticleLayers::ALL,
            field_layers: ParticleLayers::ALL,
            events: None,
            event_capacity: None,
            hit_capacity: None,
            neighbors: None,
            param_binds: Vec::new(),
            neighbors_ordered: false,
        }
    }

    /// Adds a spawner. Several add up.
    pub fn spawn(mut self, spawn: Spawn) -> Self {
        self.spawns.push(spawn);
        self
    }

    /// Particles per instance: the size of a slice (the module's `capacity` by default). Rounded
    /// up internally to a slice stride (a power of two from 16 up to 256, a multiple of 256 above
    /// that); the particles still never exceed `capacity` per instance.
    pub fn capacity(mut self, particles: u32) -> Self {
        self.capacity = Some(particles.max(1));
        self
    }

    /// Particles in the whole arena, shared by all the instances (`budget / stride` slices; one
    /// slice by default). This is the hard cap of the type: when it is full the
    /// [`on_budget_full`](Self::on_budget_full) policy applies and the type is reported as
    /// saturated.
    pub fn budget(mut self, particles: u32) -> Self {
        self.budget = Some(particles.max(1));
        self
    }

    /// How many slices `VfxCommands::emit` spawns into (taken from the budget when the first emit
    /// arrives; 1 by default). Emits are spread over them, so a high emit rate needs more than one
    /// when a slice's `capacity` cannot hold what is alive at once.
    pub fn emit_slices(mut self, slices: u32) -> Self {
        self.emit_slices = slices.max(1);
        self
    }

    /// What to do when an instance needs a slice and none is free.
    pub fn on_budget_full(mut self, policy: BudgetPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Drawing (without it, simulation only).
    pub fn render(mut self, render: ParticleRender) -> Self {
        self.render = Some(render);
        self
    }

    /// Draw order.
    pub fn sort(mut self, sort: ParticleSort) -> Self {
        self.sort = sort;
        self
    }

    /// Collision response (only with `collide = Depth`).
    pub fn collision(mut self, collision: ParticleCollision) -> Self {
        self.collision = collision;
        self
    }

    /// The collision sources the emitter uses, among the ones its module has (`collide = Depth`,
    /// `collide = Colliders`, or both): the others are off. Every source the module has is on by
    /// default. Asking for one the module does not have is an error when the type is defined.
    pub fn collide(mut self, sources: impl IntoIterator<Item = Collide>) -> Self {
        let v: Vec<Collide> = sources.into_iter().collect();
        self.collide_depth = v.contains(&Collide::Depth);
        self.collide_colliders = v.contains(&Collide::Colliders);
        self.collide_requested = v;
        self
    }

    /// The collider layers the emitter collides with (every layer by default).
    pub fn collide_layers(mut self, layers: ParticleLayers) -> Self {
        self.collide_layers = layers;
        self
    }

    /// The force-field layers that push the emitter's particles (every layer by default; only a
    /// module with `fields` reads force fields at all).
    pub fn field_layers(mut self, layers: ParticleLayers) -> Self {
        self.field_layers = layers;
        self
    }

    /// Forwards only the named typed events of the module to the CPU (the event type's name:
    /// `["RaindropHit"]`); the others are dropped on the GPU. All of them by default; `[]` turns
    /// them off.
    pub fn events<S: Into<String>>(mut self, names: impl IntoIterator<Item = S>) -> Self {
        self.events = Some(names.into_iter().map(Into::into).collect());
        self
    }

    /// Typed events the ring holds before the oldest are overwritten (the module's
    /// `events(.., capacity = N)` by default). Events the CPU did not read in time are lost and
    /// counted.
    pub fn event_capacity(mut self, events: u32) -> Self {
        self.event_capacity = Some(events.max(1));
        self
    }

    /// Collision events per frame the type keeps for its `Spawn::on_collision_of` children
    /// (16384 by default, never more than the arena's slots); more are dropped and counted.
    pub fn hit_capacity(mut self, events: u32) -> Self {
        self.hit_capacity = Some(events.max(1));
        self
    }

    /// The cell size (m) of the neighbours grid, if the module has one: the module's
    /// `neighbors(radius = ..)` by default.
    pub fn neighbors(mut self, radius: f32) -> Self {
        self.neighbors = Some(radius.max(1.0e-3));
        self
    }

    /// Makes the neighbours walk **deterministic**: the grid sorts each cell's items by particle
    /// slot after it is built, so a particle finds its neighbours in the same order every frame
    /// and every run, and a sum of floats over them is the same to the last bit. Without it the
    /// order inside a cell follows the threads' atomics. Costs one more dispatch and a sort of
    /// each cell's items (O(k²) in the k particles sharing a cell: fine for a flock whose cell is
    /// about the query radius, slow for thousands in one cell, so pick a smaller cell with
    /// [`neighbors`](Self::neighbors)).
    pub fn ordered_neighbors(mut self) -> Self {
        self.neighbors_ordered = true;
        self
    }

    /// Reads the type's counters back to the CPU with the stats stage (`alive` as drawn,
    /// `inversions`): [`ParticleTypes::counters`](crate::ParticleTypes::counters).
    pub fn with_stats(mut self) -> Self {
        self.stats = true;
        self
    }

    /// Seed of the type's particles.
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// The longest a particle of this emitter lives, in seconds. Declaring it makes the end of an
    /// instance known without asking the GPU (`stop time + max_lifetime`), and sizes the bounds
    /// estimate ([`Bounds::Speed`]). Without it, `Finished` is detected by readback.
    pub fn max_lifetime(mut self, seconds: f32) -> Self {
        self.max_lifetime = Some(seconds.max(0.0));
        self
    }

    /// Bounds for frustum culling (see [`Bounds`]).
    pub fn bounds(mut self, bounds: Bounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// With `false`, an instance that is outside every camera's frustum is **not simulated** (its
    /// particles freeze and it spawns nothing), in addition to not being drawn. The owner's clock
    /// keeps running, so a rate resumes where it left off (it catches up at most 0.1 s) and a burst
    /// that fell in the culled time goes out when the instance is seen again. Meant for ambient
    /// effects that nobody sees; the default is `true` (culled instances are still simulated, only
    /// their draw is skipped).
    pub fn simulate_when_culled(mut self, simulate: bool) -> Self {
        self.simulate_when_culled = simulate;
        self
    }

    /// Most `VfxCommands::emit` records per frame this type accepts (8192 by default); more are
    /// dropped and counted in the diagnostics.
    pub fn max_emits_per_frame(mut self, records: u32) -> Self {
        self.max_emits_per_frame = records.max(1);
        self
    }

    /// A hash of everything a type's arena is **built from** and cannot change under live
    /// instances: the module asset and type, the capacity, the budget, the emit slices, the
    /// stats stage, the sort order, whether it has bounds at all, and the renderer (its
    /// material, shape, stretch and mesh). Two emitters with the same key can swap through
    /// [`ParticleTypes::redefine_live`](crate::ParticleTypes::redefine_live) (a hot reload that
    /// only touched spawners, parameters or tracks); a different key needs the type removed and
    /// defined again.
    pub fn structure_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.type_id.hash(&mut h);
        self.module.id().hash(&mut h);
        self.module_collides.hash(&mut h);
        self.instance_capacity().hash(&mut h);
        self.budget.hash(&mut h);
        self.emit_slices.hash(&mut h);
        self.stats.hash(&mut h);
        (self.sort as u8).hash(&mut h);
        (self.bounds == Bounds::None).hash(&mut h);
        self.bounds.is_gpu().hash(&mut h);
        self.event_capacity.hash(&mut h);
        self.hit_capacity.hash(&mut h);
        // Sub-emitter links are made when a player starts.
        for sp in &self.spawns {
            match &sp.kind {
                SpawnKind::OnDeathOf { parent, per_death } => {
                    (1u8, parent, per_death).hash(&mut h);
                }
                SpawnKind::OnCollisionOf { parent, per_hit } => {
                    (2u8, parent, per_hit).hash(&mut h);
                }
                _ => {}
            }
        }
        self.neighbors.map(f32::to_bits).hash(&mut h);
        match &self.render {
            Some(r) => r.identity().hash(&mut h),
            None => 0u64.hash(&mut h),
        }
        h.finish()
    }

    /// The emitter with its budget (if one was set) multiplied by `scale`, at least one particle:
    /// what a quality setting does to a type when it is created. The default budget, one slice, is
    /// left alone.
    pub fn scaled_budget(mut self, scale: f32) -> Self {
        if (scale - 1.0).abs() > f32::EPSILON
            && let Some(b) = self.budget
        {
            self.budget = Some(((b as f32 * scale.max(0.0)) as u32).max(1));
        }
        self
    }

    /// What the module was compiled with (`#[particles(..)]`): its collision sources, hooks, events
    /// and neighbours grid.
    pub fn module_info(&self) -> crate::module::ParticleInfo {
        self.module_info
    }

    /// The name of the module's typed event type (empty without one).
    pub fn event_name(&self) -> &'static str {
        self.event_name
    }

    /// The module's name (`ParticleModule::NAME`): what [`ParticleModuleRegistry::find`](crate::ParticleModuleRegistry::find)
    /// looks up.
    pub fn module_name(&self) -> &'static str {
        self.module_name
    }

    /// The module asset.
    pub fn module(&self) -> &UntypedHandle {
        &self.module
    }

    /// The spawners.
    pub fn spawners(&self) -> &[Spawn] {
        &self.spawns
    }

    /// Replaces the spawners. A spawner schedule is read every frame, so changing it on a type
    /// that is playing (`ParticleTypes::redefine_live`) takes effect without a rebuild.
    pub fn set_spawners(&mut self, spawns: Vec<Spawn>) {
        self.spawns = spawns;
    }

    /// The declared `max_lifetime`.
    pub fn declared_max_lifetime(&self) -> Option<f32> {
        self.max_lifetime
    }

    /// Particles per instance.
    pub fn instance_capacity(&self) -> u32 {
        self.capacity.unwrap_or(self.default_capacity).max(1)
    }

    pub(crate) fn is<M: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<M>()
    }
}
