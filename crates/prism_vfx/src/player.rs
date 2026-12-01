//! [`VfxPlayer`]: plays an [`EmitterSet`] (one or more emitters built in code) with a lifecycle:
//! fire-and-forget one-shots, looping and attached effects, graceful and immediate stops,
//! prewarm, pause, time scale, restart and seek; and [`VfxCommands`], the gameplay-side
//! `emit` and `play_vfx`.
//!
//! # Where the `Vfx` asset of V4 fits
//!
//! In V2 a player plays an [`EmitterSet`]: a list of named [`Emitter`]s and an optional duration.
//! V4's `Vfx` asset (the same system plus tracks, parameters and LOD, from code or `.vfx.ron`)
//! slots in **without changing the player**: [`VfxPlayer::new`] takes `impl Into<VfxSource>`, and
//! [`VfxSource`] is `#[non_exhaustive]`, so V4 adds a `Vfx(Handle<Vfx>)` variant (and the
//! `From<Handle<Vfx>>` impl, so `VfxPlayer::new(vfx_handle)` still reads the same). Starting a
//! player only needs the set's emitters, which a `Vfx` holds as an `EmitterSet` of its own: the
//! start, the state machine, the `Finished` rules and `VfxCommands::play_vfx` stay as they are,
//! and V4 adds what the set does not have (tracks, named parameters mapped onto the four
//! per-instance `params`, LOD). The four `params` slots are the storage that named parameters
//! will bind into.

use std::hash::{Hash, Hasher};

use bevy::diagnostic::FrameCount;
use bevy::ecs::system::SystemParam;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_particles::{
    Emitter, EmitterType, InstanceId, InstanceInput, ParticleSystems, ParticleTypes, SpawnKind,
    StartError,
};

/// Seconds the hidden fast-forward of a prewarm or a seek simulates per frame.
const FAST_FORWARD_STEP: f32 = 0.1;

/// What a [`VfxPlayer`] plays. `#[non_exhaustive]`: V4 adds the `Vfx` asset here.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum VfxSource {
    /// A set of emitters built in code.
    Emitters(Handle<EmitterSet>),
}

impl From<Handle<EmitterSet>> for VfxSource {
    fn from(h: Handle<EmitterSet>) -> Self {
        VfxSource::Emitters(h)
    }
}

#[derive(Clone, Debug)]
enum SetSource {
    Inline(Box<Emitter>),
    Named(EmitterType),
}

#[derive(Clone, Debug)]
struct SetEntry {
    name: String,
    source: SetSource,
}

/// One or more emitters played together: the V2 shape of a VFX system, built in code.
///
/// Every inline emitter is its own **emitter type** (one arena, shared by all the players of this
/// set); [`emitter_of`](Self::emitter_of) puts an instance of a type defined elsewhere in the set
/// (many sets can then share one arena and its budget). A sub-emitter is an emitter whose spawners
/// include [`Spawn::on_death_of`](prism_particles::Spawn::on_death_of) naming another emitter of the
/// set.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_particles::Spawn;
/// use prism_vfx::prelude::*;
/// # #[derive(ParticleModule, Asset, TypePath, Clone)]
/// # #[particles(shader = "vfx/rocket.wesl", capacity = 64)]
/// # struct Rocket { #[param] speed: f32 }
/// # #[derive(ParticleModule, Asset, TypePath, Clone)]
/// # #[particles(shader = "vfx/burst.wesl", capacity = 256)]
/// # struct Burst { #[param] speed: f32 }
/// fn setup(
///     mut commands: Commands,
///     mut sets: ResMut<Assets<EmitterSet>>,
///     mut rockets: ResMut<Assets<Rocket>>,
///     mut bursts: ResMut<Assets<Burst>>,
/// ) {
///     let firework = sets.add(
///         EmitterSet::new()
///             .emitter("rocket", Emitter::new(rockets.add(Rocket { speed: 8.0 }))
///                 .spawn(Spawn::burst(1)).max_lifetime(1.5))
///             .emitter("burst", Emitter::new(bursts.add(Burst { speed: 5.0 }))
///                 .capacity(160)
///                 .spawn(Spawn::on_death_of("rocket", 160)).max_lifetime(1.0)),
///     );
///     commands.play_vfx(firework, Transform::from_xyz(0.0, 0.0, -3.0));
/// }
/// ```
#[derive(Asset, TypePath, Clone, Debug, Default)]
pub struct EmitterSet {
    duration: Option<f32>,
    entries: Vec<SetEntry>,
}

impl EmitterSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// A set of one emitter (named `main`).
    pub fn single(emitter: Emitter) -> Self {
        Self::new().emitter("main", emitter)
    }

    /// A set of one instance of the type `ty` (named `main`).
    pub fn single_of(ty: EmitterType) -> Self {
        Self::new().emitter_of("main", ty)
    }

    /// Adds an emitter. Its name is what `Spawn::on_death_of` of other emitters refers to.
    pub fn emitter(mut self, name: impl Into<String>, emitter: Emitter) -> Self {
        self.entries.push(SetEntry {
            name: name.into(),
            source: SetSource::Inline(Box::new(emitter)),
        });
        self
    }

    /// Adds an instance of a type defined elsewhere (`ParticleTypes::define`): its arena and
    /// budget are shared with everything else that uses the type, and its spawners are the type's.
    pub fn emitter_of(mut self, name: impl Into<String>, ty: EmitterType) -> Self {
        self.entries.push(SetEntry {
            name: name.into(),
            source: SetSource::Named(ty),
        });
        self
    }

    /// How long the set spawns, in seconds. Without it the duration is derived from the
    /// spawners: the last burst or window end; a set with an unbounded `Spawn::rate` or
    /// `Spawn::per_meter` plays until it is stopped.
    pub fn duration(mut self, seconds: f32) -> Self {
        self.duration = Some(seconds.max(0.0));
        self
    }
}

/// How [`VfxPlayer::stop`] stops an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopMode {
    /// No new spawns; the particles alive finish their lives (`Stopping`, then `Finished`).
    Graceful,
    /// Everything is cleared this frame (`Finished` at once).
    Immediate,
}

/// Where a [`VfxPlayer`] is in its life.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VfxState {
    /// Simulating hidden steps to start already "warmed up" (prewarm), or fast-forwarding to a
    /// `seek`.
    Prewarming,
    /// Spawning and drawing.
    #[default]
    Playing,
    /// No more spawns (a graceful stop, or the end of a non-looping set's duration); waiting for
    /// the last particle to die.
    Stopping,
    /// Over: every particle is dead (or it was stopped immediately, or never started because a
    /// budget was full). A player made by `play_vfx` despawns its entity at this point.
    Finished,
}

/// Plays a set of emitters at the entity's transform (a `GlobalTransform`, so it follows a parent).
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_vfx::prelude::*;
/// fn engine(mut commands: Commands, ship: Single<Entity, With<Name>>, trail: Res<Trail>) {
///     // Attached to the ship: follows it, loops, stops gracefully when the engine turns off.
///     commands.spawn((
///         VfxPlayer::new(trail.0.clone()).looping().despawn_when_finished(),
///         Transform::from_xyz(0.0, 0.0, -2.0),
///         ChildOf(*ship),
///     ));
/// }
/// fn engine_off(mut players: Query<&mut VfxPlayer>) {
///     for mut p in &mut players {
///         p.stop(StopMode::Graceful);
///     }
/// }
/// #[derive(Resource)] struct Trail(Handle<EmitterSet>);
/// ```
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct VfxPlayer {
    source: VfxSource,
    looping: bool,
    despawn: bool,
    time_scale: f32,
    paused: bool,
    prewarm: f32,
    params: [Vec4; 4],
    user: u32,
    seed: Option<u32>,
    state: VfxState,
    clock: f32,
    skipped: bool,
    stop_req: Option<StopMode>,
    restart_req: bool,
    seek_req: Option<f32>,
}

impl VfxPlayer {
    /// A player of `source` (a `Handle<EmitterSet>` now; the `Vfx` asset in V4). Plays once;
    /// [`looping`](Self::looping) repeats.
    pub fn new(source: impl Into<VfxSource>) -> Self {
        Self {
            source: source.into(),
            looping: false,
            despawn: false,
            time_scale: 1.0,
            paused: false,
            prewarm: 0.0,
            params: [Vec4::ZERO; 4],
            user: 0,
            seed: None,
            state: VfxState::Playing,
            clock: 0.0,
            skipped: false,
            stop_req: None,
            restart_req: false,
            seek_req: None,
        }
    }

    /// Repeats the set's duration until it is stopped.
    pub fn looping(mut self) -> Self {
        self.looping = true;
        self
    }

    /// Despawns the entity when the player is `Finished` (what `play_vfx` does). Do not use it on
    /// an entity that is more than the effect (a ship).
    pub fn despawn_when_finished(mut self) -> Self {
        self.despawn = true;
        self
    }

    /// Starts `seconds` into the effect: the first seconds are simulated hidden (a few frames),
    /// so a campfire does not start empty. State `Prewarming` until then.
    pub fn with_prewarm(mut self, seconds: f32) -> Self {
        self.prewarm = seconds.max(0.0);
        self
    }

    /// Time scale (1 = real time, 0 pauses).
    pub fn with_time_scale(mut self, scale: f32) -> Self {
        self.time_scale = scale.max(0.0);
        self
    }

    /// The four per-instance parameters (`in.instance.params` in WESL): two explosions with
    /// different parameters are still one dispatch.
    pub fn with_params(mut self, params: [Vec4; 4]) -> Self {
        self.params = params;
        self
    }

    /// A free `u32` for the game (`in.instance.user`).
    pub fn with_user(mut self, user: u32) -> Self {
        self.user = user;
        self
    }

    /// A fixed seed (otherwise every player gets its own).
    pub fn with_seed(mut self, seed: u32) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Sets one of the four per-instance parameters while playing.
    pub fn set_param(&mut self, slot: usize, value: Vec4) {
        self.params[slot] = value;
    }

    /// Where the player is in its life.
    pub fn state(&self) -> VfxState {
        self.state
    }

    /// Is it `Finished`?
    pub fn is_finished(&self) -> bool {
        self.state == VfxState::Finished
    }

    /// The effect's clock in seconds (scaled; includes a prewarm or a seek's fast-forward; wraps
    /// at the duration of a looping effect).
    pub fn time(&self) -> f32 {
        self.clock
    }

    /// `true` if the player never started because a type's budget was full (`BudgetPolicy::Skip`).
    pub fn was_skipped(&self) -> bool {
        self.skipped
    }

    /// Stops the effect.
    pub fn stop(&mut self, mode: StopMode) {
        self.stop_req = Some(mode);
    }

    /// Pauses (nothing is simulated or spawned, particles stay put).
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resumes after [`pause`](Self::pause).
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Is it paused?
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Time scale (1 = real time, 0 pauses).
    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = scale.max(0.0);
    }

    /// Starts over: the particles are cleared and the clock goes back to 0 (a finished player
    /// that was not despawned plays again).
    pub fn restart(&mut self) {
        self.restart_req = true;
    }

    /// Goes to `seconds` of the effect: it restarts if that is in the past, and fast-forwards
    /// hidden (a few frames, state `Prewarming`) to get there. For cutscenes and the inspector's
    /// timeline.
    pub fn seek(&mut self, seconds: f32) {
        self.seek_req = Some(seconds.max(0.0));
    }
}

/// System sets of the VFX layer (`PreUpdate`).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VfxPlayerSystems {
    /// The players and `ParticleEffect`s advance their instances (before the arenas prepare
    /// their frame).
    Players,
}

struct PlayerInstance {
    id: InstanceId,
    /// Index of the instance that receives this one's deaths' children (`OnDeathOf`).
    parent: Option<usize>,
    /// Longest time from the end of spawning to the last particle's death, if every emitter
    /// on the chain declared a `max_lifetime`.
    chain_life: Option<f32>,
    /// `readback_frame` at which it was seen empty.
    done_frame: Option<u32>,
    lost: bool,
}

struct Runtime {
    instances: Vec<PlayerInstance>,
    clock: f32,
    ff_left: f32,
    duration: Option<f32>,
    stop_clock: f32,
    stop_frame: u32,
    seed: u32,
    /// A fast-forward step proposed to the arena and not yet seen processed: `(clock after it,
    /// seconds it covers, the instances' step count when proposed)`. The fast-forward only goes
    /// on when the arena processed the last one, so a prewarm does not skip over the frames in
    /// which the shaders were still compiling.
    pending: Option<(f32, f32, u32)>,
}

#[derive(Resource, Default)]
pub(crate) struct Runtimes {
    map: HashMap<Entity, Runtime>,
    plays: u32,
}

pub(crate) fn build(app: &mut App) {
    app.init_asset::<EmitterSet>()
        .init_resource::<Runtimes>()
        .configure_sets(
            PreUpdate,
            VfxPlayerSystems::Players
                .after(ParticleSystems::Tick)
                .before(ParticleSystems::Init),
        )
        .add_systems(PreUpdate, players.in_set(VfxPlayerSystems::Players));
}

fn hash<T: Hash>(v: T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// The longest an emitter's particles live after spawning stops, including its parent chain.
fn chain_life(entries: &[(EmitterType, Option<f32>, Option<usize>)], i: usize) -> Option<f32> {
    let (_, own, parent) = entries[i];
    let own = own?;
    match parent {
        Some(p) if p != i => Some(own + chain_life(entries, p)?),
        _ => Some(own),
    }
}

/// The time at which an emitter's spawners stop, if they do.
fn spawn_end(e: &Emitter) -> Option<f32> {
    let mut end = 0.0f32;
    for s in e.spawners() {
        match s.kind() {
            SpawnKind::OnDeathOf { .. } => {}
            _ => end = end.max(s.ends_at()?),
        }
    }
    Some(end)
}

#[allow(clippy::too_many_arguments)]
fn start(
    entity: Entity,
    set: &EmitterSet,
    p: &VfxPlayer,
    xf: &GlobalTransform,
    types: &mut ParticleTypes,
    set_key: u64,
    seed: u32,
    visible: bool,
) -> Result<Runtime, StartError> {
    // Types: inline emitters are one type per (set, name).
    let mut keys: Vec<EmitterType> = Vec::new();
    for e in &set.entries {
        let key = match &e.source {
            SetSource::Inline(em) => {
                let key = EmitterType::derived(set_key, &e.name);
                if !types.is_defined(&key)
                    && let Err(err) = types.define(&key, (**em).clone())
                {
                    error!("VfxPlayer on {entity:?}, emitter `{}`: {err}", e.name);
                    return Err(StartError::UnknownType);
                }
                key
            }
            SetSource::Named(t) => *t,
        };
        if !types.is_defined(&key) {
            error!(
                "VfxPlayer on {entity:?}, emitter `{}`: the type `{}` is not defined",
                e.name,
                key.name()
            );
            return Err(StartError::UnknownType);
        }
        keys.push(key);
    }
    // Sub-emitter links.
    let mut parents: Vec<Option<usize>> = vec![None; keys.len()];
    for (i, key) in keys.iter().enumerate() {
        let Some(em) = types.emitter(key).cloned() else {
            continue;
        };
        for s in em.spawners() {
            if let SpawnKind::OnDeathOf { parent, per_death } = s.kind() {
                match set.entries.iter().position(|e| &e.name == parent) {
                    Some(pi) if pi != i => {
                        types.link_parent(key, &keys[pi], *per_death);
                        parents[i] = Some(pi);
                    }
                    _ => error!(
                        "VfxPlayer on {entity:?}: emitter `{}` is `on_death_of(\"{parent}\")`, \
                         but the set has no other emitter of that name",
                        set.entries[i].name
                    ),
                }
            }
        }
    }
    // Duration: declared, or the end of the spawners.
    let mut duration = set.duration;
    if duration.is_none() {
        let mut end = Some(0.0f32);
        for key in &keys {
            end = match (end, types.emitter(key).and_then(spawn_end)) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        }
        duration = end;
    }
    let chain: Vec<(EmitterType, Option<f32>, Option<usize>)> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| {
            (
                *k,
                types.emitter(k).and_then(Emitter::declared_max_lifetime),
                parents[i],
            )
        })
        .collect();
    // Emitters without a declared longest life find their end by readback.
    for (i, key) in keys.iter().enumerate() {
        if chain_life(&chain, i).is_none() {
            types.require_readback(key);
        }
    }
    // Instances.
    let mut instances: Vec<PlayerInstance> = Vec::new();
    let mut result = Ok(());
    for (i, key) in keys.iter().enumerate() {
        let input = InstanceInput {
            world_from_local: xf.to_matrix(),
            time: 0.0,
            dt: 0.0,
            paused: false,
            spawning: true,
            visible,
            params: p.params,
            user: p.user,
            seed: seed ^ (i as u32).wrapping_mul(0x9e37_79b9),
            extra_spawns: 0,
        };
        match types.start(key, input) {
            Ok(id) => instances.push(PlayerInstance {
                id,
                parent: parents[i],
                chain_life: chain_life(&chain, i),
                done_frame: None,
                lost: false,
            }),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    if let Err(e) = result {
        for pi in &instances {
            types.release(pi.id);
        }
        return Err(e);
    }
    for pi in &instances {
        if let Some(parent) = pi.parent {
            types.link_instances(instances[parent].id, pi.id);
        }
    }
    Ok(Runtime {
        instances,
        clock: 0.0,
        ff_left: 0.0,
        duration,
        stop_clock: 0.0,
        stop_frame: 0,
        seed,
        pending: None,
    })
}

fn release_all(rt: &mut Runtime, types: &mut ParticleTypes) {
    for pi in rt.instances.drain(..) {
        types.release(pi.id);
    }
}

/// Is every emitter of the player done? Parents before children (a child's particles come from its
/// parent's deaths).
fn all_done(rt: &mut Runtime, types: &ParticleTypes, margin: f32) -> bool {
    let since_stop = rt.clock - rt.stop_clock;
    let n = rt.instances.len();
    for _ in 0..=n {
        let mut changed = false;
        for i in 0..n {
            if rt.instances[i].done_frame.is_some() || rt.instances[i].lost {
                continue;
            }
            let parent_frame = match rt.instances[i].parent {
                Some(p) => match (rt.instances[p].lost, rt.instances[p].done_frame) {
                    (true, _) => Some(0),
                    (false, f) => f,
                },
                None => Some(0),
            };
            let Some(parent_frame) = parent_frame else {
                continue;
            };
            let id = rt.instances[i].id;
            let done = match rt.instances[i].chain_life {
                // Bounded lifetimes: no GPU round trip.
                Some(life) => since_stop >= life + margin,
                None => match types.report(id) {
                    None => true,
                    Some(r) => {
                        let seen = r.readback_frame
                            >= r.last_spawn_frame.max(rt.stop_frame).max(parent_frame);
                        seen && r.alive == Some(0)
                    }
                },
            };
            if done {
                let frame = types
                    .report(id)
                    .map_or(parent_frame, |r| r.readback_frame.max(parent_frame));
                rt.instances[i].done_frame = Some(frame);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    rt.instances
        .iter()
        .all(|i| i.lost || i.done_frame.is_some())
}

/// Advances every player: starts new ones, handles the requests (stop, restart, seek), steps the
/// clock, feeds the instances and detects `Finished`.
#[allow(clippy::too_many_arguments)]
fn players(
    mut commands: Commands,
    time: Res<Time>,
    frame: Res<FrameCount>,
    sets: Res<Assets<EmitterSet>>,
    mut types: ResMut<ParticleTypes>,
    mut rts: ResMut<Runtimes>,
    mut removed: RemovedComponents<VfxPlayer>,
    mut q: Query<(Entity, &mut VfxPlayer, &GlobalTransform)>,
) {
    for e in removed.read() {
        if let Some(mut rt) = rts.map.remove(&e) {
            release_all(&mut rt, &mut types);
        }
    }
    let dt_frame = time.delta_secs().min(1.0 / 30.0);
    for (entity, mut p, xf) in &mut q {
        if p.state == VfxState::Finished && !p.restart_req {
            continue;
        }
        let VfxSource::Emitters(handle) = p.source.clone();
        // Start.
        if !rts.map.contains_key(&entity) || p.restart_req {
            let Some(set) = sets.get(&handle) else {
                continue; // still loading
            };
            if let Some(mut old) = rts.map.remove(&entity) {
                release_all(&mut old, &mut types);
            }
            rts.plays = rts.plays.wrapping_add(1);
            let seed = p.seed.unwrap_or_else(|| hash((entity, rts.plays)) as u32);
            let hidden = p.prewarm > 0.0;
            match start(
                entity,
                set,
                &p,
                xf,
                &mut types,
                hash(handle.id()),
                seed,
                !hidden,
            ) {
                Ok(mut rt) => {
                    rt.ff_left = p.prewarm;
                    p.state = if hidden {
                        VfxState::Prewarming
                    } else {
                        VfxState::Playing
                    };
                    p.skipped = false;
                    p.restart_req = false;
                    p.clock = 0.0;
                    rts.map.insert(entity, rt);
                }
                Err(err) => {
                    if err == StartError::BudgetFull {
                        // The type reports itself as saturated (once per episode, with its name).
                        debug!(
                            "VfxPlayer on {entity:?} was skipped: an emitter type's budget is full"
                        );
                    }
                    p.skipped = true;
                    p.state = VfxState::Finished;
                    p.restart_req = false;
                    if p.despawn {
                        commands.entity(entity).despawn();
                    }
                    continue;
                }
            }
        }
        let Some(rt) = rts.map.get_mut(&entity) else {
            continue;
        };
        // Requests.
        if let Some(mode) = p.stop_req.take() {
            match mode {
                StopMode::Immediate => {
                    release_all(rt, &mut types);
                    p.state = VfxState::Finished;
                    if p.despawn {
                        commands.entity(entity).despawn();
                    }
                    continue;
                }
                StopMode::Graceful => {
                    if !matches!(p.state, VfxState::Stopping | VfxState::Finished) {
                        p.state = VfxState::Stopping;
                        rt.stop_clock = rt.clock;
                        rt.stop_frame = frame.0;
                    }
                }
            }
        }
        if let Some(t) = p.seek_req.take() {
            if t < rt.clock {
                for pi in &rt.instances {
                    types.reset(pi.id);
                }
                rt.clock = 0.0;
                for pi in &mut rt.instances {
                    pi.done_frame = None;
                }
            }
            rt.ff_left = (t - rt.clock).max(0.0);
            if matches!(p.state, VfxState::Stopping) {
                p.state = VfxState::Playing;
            }
            if rt.ff_left > 0.0 {
                p.state = VfxState::Prewarming;
            }
        }
        // The step. A fast-forward (prewarm, seek) proposes one step at a time and commits it when
        // the arena processed it.
        let steps_now = rt
            .instances
            .first()
            .and_then(|pi| types.report(pi.id))
            .map_or(0, |r| r.steps);
        if let Some((clock, covered, at)) = rt.pending
            && steps_now > at
        {
            rt.clock = clock;
            rt.ff_left = (rt.ff_left - covered).max(0.0);
            if rt.ff_left <= f32::EPSILON {
                rt.ff_left = 0.0;
            }
            rt.pending = None;
        }
        let ff = rt.ff_left > 0.0;
        let (step, visible) = if ff {
            if rt.pending.is_none() {
                let s = rt.ff_left.min(FAST_FORWARD_STEP);
                rt.pending = Some((rt.clock + s, s, steps_now));
            }
            let (clock, covered, _) = rt.pending.unwrap_or((rt.clock, 0.0, 0));
            // The instances see the proposed clock; ours moves when it is committed.
            let _ = clock;
            (covered, false)
        } else if p.paused {
            (0.0, true)
        } else {
            (dt_frame * p.time_scale, true)
        };
        if rt.ff_left <= 0.0 && rt.pending.is_none() && p.state == VfxState::Prewarming {
            p.state = VfxState::Playing;
        }
        if !ff {
            rt.clock += step;
        }
        // The duration: loop, or stop spawning after this frame's spawns (a burst at the very end,
        // or at 0 of a zero-length set, still goes out).
        let mut ends = false;
        if matches!(p.state, VfxState::Playing | VfxState::Prewarming)
            && let Some(d) = rt.duration
            && rt.clock >= d
        {
            if p.looping && d > 0.0 {
                while rt.clock >= d {
                    rt.clock -= d;
                }
            } else {
                ends = true;
            }
        }
        p.clock = rt.clock;
        // The instances.
        let input_time = rt.pending.map_or(rt.clock, |(clock, _, _)| clock);
        let spawning = matches!(p.state, VfxState::Playing | VfxState::Prewarming);
        let matrix = xf.to_matrix();
        for (i, pi) in rt.instances.iter_mut().enumerate() {
            if pi.lost {
                continue;
            }
            let input = InstanceInput {
                world_from_local: matrix,
                time: input_time,
                dt: step,
                paused: p.paused && rt.ff_left <= 0.0,
                spawning,
                visible,
                params: p.params,
                user: p.user,
                seed: rt.seed ^ (i as u32).wrapping_mul(0x9e37_79b9),
                extra_spawns: 0,
            };
            if !types.set_input(pi.id, input) {
                // Lost its slice to a steal.
                pi.lost = true;
            }
        }
        if ends {
            p.state = VfxState::Stopping;
            rt.stop_clock = rt.clock;
            rt.stop_frame = frame.0;
        }
        // Finished?
        let over = if p.state == VfxState::Stopping {
            all_done(rt, &types, 2.0 * dt_frame + 0.01)
        } else {
            rt.instances.iter().all(|i| i.lost)
        };
        if over {
            release_all(rt, &mut types);
            p.state = VfxState::Finished;
            if p.despawn {
                commands.entity(entity).despawn();
            }
        }
    }
}

// --------------------------------------------------------------------------------------------
// Gameplay-side commands
// --------------------------------------------------------------------------------------------

/// Gameplay-side VFX commands as a `SystemParam`: `emit` writes impacts into a per-type buffer
/// (no entity per hit), `play` plays an effect.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_vfx::prelude::*;
/// static IMPACT_SPARKS: EmitterType = EmitterType::new("impact_sparks");
/// #[derive(Message)] struct BulletHit { position: Vec3, normal: Vec3 }
/// fn bullet_impacts(mut hits: MessageReader<BulletHit>, mut vfx: VfxCommands) {
///     for hit in hits.read() {
///         // Batched: all impacts of the frame are one small upload and one spawn dispatch.
///         vfx.emit(&IMPACT_SPARKS, hit.position, hit.normal, 24);
///     }
/// }
/// ```
#[derive(SystemParam)]
pub struct VfxCommands<'w, 's> {
    types: ResMut<'w, ParticleTypes>,
    commands: Commands<'w, 's>,
}

impl VfxCommands<'_, '_> {
    /// Spawns `count` particles of the type `ty` at `position`, with `normal` for
    /// `SpawnInput.emit_normal`. All the emits of a frame become one upload and one spawn
    /// dispatch per type. Returns `false` (and logs once) if the type is not defined, and `false`
    /// if the frame's records are full (counted as dropped in
    /// [`ParticleDiagnostics`](prism_particles::ParticleDiagnostics)).
    pub fn emit(&mut self, ty: &EmitterType, position: Vec3, normal: Vec3, count: u32) -> bool {
        self.emit_user(ty, position, normal, count, 0)
    }

    /// Like [`emit`](Self::emit), with a `user` value for `SpawnInput.emit_user` (a material id, a
    /// team, a surface kind).
    pub fn emit_user(
        &mut self,
        ty: &EmitterType,
        position: Vec3,
        normal: Vec3,
        count: u32,
        user: u32,
    ) -> bool {
        if !self.types.is_defined(ty) {
            warn_once!(
                "VfxCommands::emit: the emitter type `{}` is not defined (ParticleTypes::define)",
                ty.name()
            );
            return false;
        }
        self.types.emit(ty, position, normal, count, user)
    }

    /// Plays `source` once at `transform`; the entity despawns itself when the effect is
    /// `Finished`.
    pub fn play(
        &mut self,
        source: impl Into<VfxSource>,
        transform: Transform,
    ) -> EntityCommands<'_> {
        self.commands.play_vfx(source, transform)
    }
}

/// `commands.play_vfx(handle, transform)`: fire and forget.
pub trait PlayVfx {
    /// Plays `source` once at `transform`; the entity despawns itself when the effect is
    /// `Finished`. Returns the entity's commands, so you can add components (or a different
    /// `VfxPlayer`, to override the defaults).
    fn play_vfx(
        &mut self,
        source: impl Into<VfxSource>,
        transform: Transform,
    ) -> EntityCommands<'_>;
}

impl PlayVfx for Commands<'_, '_> {
    fn play_vfx(
        &mut self,
        source: impl Into<VfxSource>,
        transform: Transform,
    ) -> EntityCommands<'_> {
        self.spawn((VfxPlayer::new(source).despawn_when_finished(), transform))
    }
}
