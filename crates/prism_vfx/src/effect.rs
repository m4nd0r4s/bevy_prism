//! The [`ParticleEffect`] component, an effect's buffers and the systems that record the frame.

use std::any::TypeId;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::UntypedHandle;
use bevy::diagnostic::FrameCount;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_compute::GpuCommandQueue;
use prism_compute::prelude::*;
use prism_gpu::prelude::*;
use prism_instances::{GpuInstances, InstanceTransform, InstancedMaterial};
use prism_material::SurfaceMaterial;
use prism_std::prelude::{ArgsFromCount, Compact, RadixSort, SortScratch};

use crate::kernels::{VfxBegin, VfxCollideKernel, VfxGather, VfxKeys, VfxSim, VfxSplit, VfxStats};
use crate::types::{
    KeyId, Particle, ParticleCore, ParticleLook, VfxCollideSettings, VfxFrame, counters as c,
};
use crate::{VfxCollide, VfxModule};

/// Particle draw order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VfxSort {
    /// Unsorted (additive, or opaque).
    #[default]
    None,
    /// Back to front by distance to the camera (`RadixSort` on the GPU), for alpha blending.
    BackToFront,
}

/// Response to depth collision (`#[vfx(collide = Depth)]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxCollision {
    /// Fraction of the normal velocity returned on bounce.
    pub bounce: f32,
    /// Fraction of the tangential velocity lost on bounce.
    pub friction: f32,
    /// Minimum thickness (m) behind the surface that still counts as "just passed through".
    pub thickness: f32,
    /// Scene floor height: a particle below it where the depth sees nothing (off screen, behind
    /// an object) dies, and [`ParticleEffectStats::tunnel`] counts the ones that ended up below
    /// the visible floor.
    pub floor: Option<f32>,
}

impl Default for VfxCollision {
    fn default() -> Self {
        Self {
            bounce: 0.35,
            friction: 0.15,
            thickness: 0.3,
            floor: None,
        }
    }
}

/// A `SurfaceMaterial` that draws an effect's particles: reads the instances
/// (`InstanceTransform`: position + size, color) from a `#[storage(read)]` that the effect binds.
///
/// ```ignore
/// #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
/// #[material(shader = "materials/spark.wesl", blend = Additive, prepass = false, shadows = false)]
/// struct Spark { #[storage(read)] instances: GpuBuffer<InstanceTransform> }
/// impl VfxMaterial for Spark {
///     fn set_instances(&mut self, b: GpuBuffer<InstanceTransform>) { self.instances = b; }
/// }
/// ```
///
/// In WESL, `bevy_prism::vfx::draw::billboard(in, spark::instances[in.instance_index])` does the
/// `vertex()`.
pub trait VfxMaterial: SurfaceMaterial {
    /// Binds the effect's instance buffer (called once, when the effect is created).
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>);
}

type Install = dyn Fn(&mut World, &GpuBuffer<InstanceTransform>) -> InstancedMaterial + Send + Sync;

/// How to draw an effect's particles.
#[derive(Clone)]
pub struct VfxRender(Arc<Install>);

impl VfxRender {
    /// Billboards (the 1×1 quad facing the camera) with the material `material`, one asset **per
    /// effect** (the effect binds its own instance buffer into it).
    pub fn billboard<M: VfxMaterial>(material: Handle<M>) -> Self {
        Self(Arc::new(move |world, draw| {
            if let Some(mut m) = world.resource_mut::<Assets<M>>().get_mut(&material) {
                m.set_instances(draw.clone());
            }
            InstancedMaterial::new(material.clone())
        }))
    }
}

impl std::fmt::Debug for VfxRender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VfxRender")
    }
}

/// A particle emitter of an effect type (`VfxModule`). The entity's `Transform` is the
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
    pub render: Option<VfxRender>,
    /// Draw order.
    pub sort: VfxSort,
    /// Collision response (only with `collide = Depth`).
    pub collision: VfxCollision,
    /// Reads counters back to the CPU every frame ([`ParticleEffectStats`]).
    pub stats: bool,
    /// Particle seed.
    pub seed: u32,
}

impl ParticleEffect {
    /// An emitter of the effect `module` (the type registered with `add_vfx_module::<M>()`).
    pub fn new<M: VfxModule>(module: Handle<M>) -> Self {
        Self {
            module: module.untyped(),
            type_id: TypeId::of::<M>(),
            spawn_rate: 0.0,
            burst: 0,
            parent: None,
            render: None,
            sort: VfxSort::None,
            collision: VfxCollision::default(),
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
    pub fn render(mut self, render: VfxRender) -> Self {
        self.render = Some(render);
        self
    }

    /// Draw order.
    pub fn sort(mut self, sort: VfxSort) -> Self {
        self.sort = sort;
        self
    }

    /// Collision response.
    pub fn collision(mut self, collision: VfxCollision) -> Self {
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

    /// The effect asset.
    pub fn module(&self) -> &UntypedHandle {
        &self.module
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
    /// Particles below the visible floor after collision (with `VfxCollision::floor`).
    pub tunnel: u32,
    /// Spawns since the start.
    pub born: u32,
    /// Deaths written as sub-emitter events since the start (only in an effect with children).
    pub deaths: u32,
}

/// An effect's GPU buffers (created when the effect appears). Tests and examples can read them
/// (via `CpuMirror`).
#[derive(Component, Clone)]
pub struct VfxBuffers {
    capacity: u32,
    particles: GpuBuffer<ParticleCore>,
    looks: GpuBuffer<ParticleLook>,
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
    has_children: bool,
    has_view: bool,
    view_job: Option<Entity>,
    draw_entity: Option<Entity>,
}

impl VfxBuffers {
    /// Capacity.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }
    /// Position, age, velocity and lifetime of each slot (`life <= 0` = dead).
    pub fn particles(&self) -> &GpuBuffer<ParticleCore> {
        &self.particles
    }
    /// Color, size and `custom` of each slot.
    pub fn looks(&self) -> &GpuBuffer<ParticleLook> {
        &self.looks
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
    /// The draw entity (`GpuInstances` + `InstancedMaterial`), if there is a [`VfxRender`].
    pub fn draw_entity(&self) -> Option<Entity> {
        self.draw_entity
    }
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

impl ParticleEffect {
    pub(crate) fn is<M: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<M>()
    }
}

/// `prism_vfx` system sets (`PreUpdate`).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VfxSystems {
    /// Creates the buffers of new effects.
    Init,
    /// Prepares each effect's dispatches.
    Prepare,
    /// Records the dispatches (all phases of all effects, in order).
    Record,
}

/// Registration marker of an effect type.
#[derive(Resource)]
pub(crate) struct Registered<M>(PhantomData<fn() -> M>);

impl<M> Default for Registered<M> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

/// Handles of the effect modules (kept loaded).
#[derive(Resource, Default)]
pub(crate) struct UserModules(pub Vec<UntypedHandle>);

type Recipe = Box<dyn FnOnce(&mut GpuCommands) + Send + Sync>;

/// The frame's dispatches, per phase (all phases of all effects, in this order).
#[derive(Resource, Default)]
pub(crate) struct Recipes {
    begin: Vec<Recipe>,
    spawn: Vec<Recipe>,
    update: Vec<Recipe>,
    events: Vec<Recipe>,
    post: Vec<Recipe>,
}

/// Who owns what, for cleanup when an effect is removed.
#[derive(Resource, Default)]
struct Owned(HashMap<Entity, Vec<Entity>>);

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Recipes>()
        .init_resource::<UserModules>()
        .init_resource::<Owned>()
        .configure_sets(
            PreUpdate,
            (VfxSystems::Init, VfxSystems::Prepare, VfxSystems::Record).chain(),
        )
        .add_systems(
            PreUpdate,
            (
                link_parents.in_set(VfxSystems::Init).after(init_marker),
                init_marker.in_set(VfxSystems::Init),
                record.in_set(VfxSystems::Record),
                (read_stats, cleanup).after(VfxSystems::Record),
            ),
        );
}

/// Ordering point: the `init::<M>` systems run before it.
fn init_marker() {}

pub(crate) fn add_systems<M: VfxModule>(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            init::<M>.in_set(VfxSystems::Init).before(init_marker),
            prepare::<M>.in_set(VfxSystems::Prepare),
        ),
    );
}

/// Creates the buffers, the per-camera job and the draw entity of each new effect of type `M`.
fn init<M: VfxModule>(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut owned: ResMut<Owned>,
    effects: Query<(Entity, &ParticleEffect), Without<VfxBuffers>>,
) {
    for (entity, e) in &effects {
        if !e.is::<M>() {
            continue;
        }
        let info = M::info();
        let cap = info.capacity.max(1);
        let n = u64::from(cap);
        let collide = info.collide == VfxCollide::Depth;
        let sort = e.sort == VfxSort::BackToFront;
        let mut init_counters = vec![0u32; c::LEN];
        init_counters[c::DEAD] = cap;
        let mut b = VfxBuffers {
            capacity: cap,
            particles: gpu.buffer_uninit(n), // zeroed by wgpu: life = 0 → all dead
            looks: gpu.buffer_uninit(n),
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
            scratch: sort.then(|| SortScratch::new(&mut gpu, n, true)),
            args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
            event_args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
            draw: gpu.buffer_uninit(n),
            has_children: false,
            has_view: collide || sort,
            view_job: None,
            draw_entity: None,
        };
        let mut children = Vec::new();
        if collide {
            let s = e.collision;
            let job = commands
                .spawn((
                    VfxCollideKernel {
                        particles: b.particles.clone(),
                        pairs: b.pairs.clone(),
                        flags: b.flags.clone(),
                        counters: b.counters.clone(),
                        settings: collide_settings(&s, 0.0),
                        view: ViewBinding,
                        depth: ViewBinding,
                        normal: ViewBinding,
                    },
                    Dispatch::per_element(&b.particles),
                    GpuStage::AfterPrepass,
                    Name::new(format!("prism_vfx: {} (collision)", M::NAME)),
                ))
                .id();
            b.view_job = Some(job);
            children.push(job);
        } else if sort {
            let job = commands
                .spawn((
                    VfxKeys {
                        particles: b.particles.clone(),
                        pairs: b.pairs.clone(),
                        flags: b.flags.clone(),
                        view: ViewBinding,
                    },
                    Dispatch::per_element(&b.particles),
                    GpuStage::AfterPrepass,
                    Name::new(format!("prism_vfx: {} (keys)", M::NAME)),
                ))
                .id();
            b.view_job = Some(job);
            children.push(job);
        }
        if let Some(render) = e.render.clone() {
            let quad = meshes.add(Rectangle::new(1.0, 1.0));
            let draw = b.draw.clone();
            let count = b.count.clone();
            let id = commands
                .spawn((
                    Mesh3d(quad),
                    GpuInstances::indirect_at(&draw, &count, 0),
                    Transform::IDENTITY,
                    Name::new(format!("prism_vfx: {} (draw)", M::NAME)),
                ))
                .id();
            commands.queue(move |world: &mut World| {
                let material = (render.0)(world, &draw);
                if let Ok(mut ent) = world.get_entity_mut(id) {
                    ent.insert(material);
                }
            });
            b.draw_entity = Some(id);
            children.push(id);
        }
        owned.0.insert(entity, children);
        let mut ent = commands.entity(entity);
        if e.stats {
            ent.insert((CpuMirror::new(&b.counters), ParticleEffectStats::default()));
        }
        ent.insert((b, VfxRuntime::default()));
    }
}

fn collide_settings(s: &VfxCollision, dt: f32) -> VfxCollideSettings {
    let mut v = VfxCollideSettings::default();
    v.dt = dt;
    v.bounce = s.bounce;
    v.friction = s.friction;
    v.floor = s.floor.unwrap_or(0.0);
    v.thickness = s.thickness;
    v.has_floor = u32::from(s.floor.is_some());
    v
}

/// A parent with children writes death events: an event buffer with the parent's capacity.
fn link_parents(
    mut gpu: GpuAssets,
    children: Query<&ParticleEffect>,
    mut buffers: Query<&mut VfxBuffers>,
) {
    for e in &children {
        let Some((parent, _)) = e.parent else {
            continue;
        };
        let Ok(mut b) = buffers.get_mut(parent) else {
            continue;
        };
        if !b.has_children {
            b.has_children = true;
            b.events = gpu.buffer_uninit(u64::from(b.capacity));
        }
    }
}

/// Prepares the frame's dispatches for effects of type `M`.
#[allow(clippy::too_many_arguments)]
fn prepare<M: VfxModule>(
    time: Res<Time>,
    frame_count: Res<FrameCount>,
    queue: Option<Res<GpuCommandQueue>>,
    modules: Res<Assets<M>>,
    mut recipes: ResMut<Recipes>,
    mut effects: Query<(
        Entity,
        &mut ParticleEffect,
        &VfxBuffers,
        &mut VfxRuntime,
        &GlobalTransform,
    )>,
    parents: Query<&VfxBuffers>,
    mut collide_jobs: Query<&mut VfxCollideKernel>,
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
        let Some(module) = modules.get(e.module.id().typed::<M>()) else {
            continue;
        };
        let params = module.params();
        // Sub-emitter: the parent's buffers.
        let parent = match e.parent {
            Some((p, n)) => match parents.get(p) {
                Ok(pb) if pb.has_children => Some((pb.events.clone(), pb.counters.clone(), n)),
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
        if let Some(job) = b.view_job
            && let Ok(mut k) = collide_jobs.get_mut(job)
        {
            let s = collide_settings(&e.collision, dt);
            if k.settings.dt != s.dt || k.settings.bounce != s.bounce {
                k.settings = s;
            } else {
                k.bypass_change_detection().settings = s;
            }
        }
        let flags = u32::from(b.has_children) | (u32::from(b.has_view) << 1);
        let mut frame = VfxFrame::default();
        frame.world_from_local = xf.to_matrix();
        frame.dt = dt;
        frame.time = time.elapsed_secs();
        frame.frame = rt.frame;
        frame.phase = 2;
        frame.spawn_n = spawn_n;
        frame.seed = e.seed;
        frame.per_event = parent.as_ref().map_or(0, |p| p.2);
        frame.flags = flags;
        let (pe, pc) = parent
            .as_ref()
            .map_or((b.dummy_particles.clone(), b.dummy_counters.clone()), |p| {
                (p.0.clone(), p.1.clone())
            });
        let sim = VfxSim::<M> {
            particles: b.particles.clone(),
            looks: b.looks.clone(),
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
            gpu.dispatch(VfxBegin { counters }).threads(1).stage(st);
        }));
        if spawn_n > 0 {
            let mut k = sim.clone();
            k.frame.phase = 1;
            recipes.spawn.push(Box::new(move |gpu| {
                gpu.dispatch(k).threads(spawn_n).stage(st);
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
        let stats = e.stats;
        recipes
            .post
            .push(Box::new(move |gpu| post(gpu, &b2, stats)));
    }
}

/// Live → (order) → instances.
fn post(gpu: &mut GpuCommands, b: &VfxBuffers, stats: bool) {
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
        let split = VfxSplit {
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
    let gather = VfxGather {
        particles: b.particles.clone(),
        looks: b.looks.clone(),
        vals: b.vals.clone(),
        count: b.count.clone(),
        draw: b.draw.clone(),
    };
    gpu.dispatch(gather).indirect(&b.args, 0).stage(st);
    if stats {
        // Unsorted, the "keys" are the compacted indices (ascending: 0 inversions).
        let keys = if b.iota.is_some() { &b.vals } else { &b.keys };
        let s = VfxStats {
            keys: keys.clone(),
            count: b.count.clone(),
            counters: b.counters.clone(),
        };
        gpu.dispatch(s).per_element(keys).stage(st);
    }
}

/// Records all phases of all effects, in order: begins, spawns, updates, events (children read
/// what their parents wrote this frame) and the rest.
fn record(mut gpu: GpuCommands, mut recipes: ResMut<Recipes>) {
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

fn read_stats(mut q: Query<(&CpuMirror<u32>, &mut ParticleEffectStats), With<VfxBuffers>>) {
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
