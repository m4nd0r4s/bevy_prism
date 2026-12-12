//! [`VfxPlayer`]: plays an [`EmitterSet`] (one or more emitters built in code) with a lifecycle:
//! fire-and-forget one-shots, looping and attached effects, graceful and immediate stops,
//! prewarm, pause, time scale, restart and seek; and [`VfxCommands`], the gameplay-side
//! `emit` and `play_vfx`.
//!
//! # Playing a `Vfx`
//!
//! [`VfxPlayer::new`] takes `impl Into<VfxSource>`: a `Handle<EmitterSet>` (V2's emitters built in
//! code) or a `Handle<Vfx>` (the same emitters plus tracks, named parameters, LOD and quality
//! switches, from code or a `.vfx.ron`). The start, the state machine, the `Finished` rules,
//! prewarm, seek and `play_vfx` are shared. A `Vfx`'s named parameters are packed into the four
//! per-instance `params` that V2 already had (`in.instance.params` in WESL).

use std::hash::{Hash, Hasher};

use bevy::camera::visibility::RenderLayers;
use bevy::diagnostic::FrameCount;
use bevy::ecs::system::SystemParam;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_particles::{
    Emitter, EmitterType, EventKind, InstanceId, InstanceInput, LodCamera, ParticleSystems,
    ParticleTypes, SpawnKind, StartError,
};

use crate::params::{ErasedParams, ParamSet, ParamValue, VfxParams};
use crate::quality::VfxQuality;
use crate::vfx::Vfx;

/// Seconds the hidden fast-forward of a prewarm or a seek simulates per frame.
const FAST_FORWARD_STEP: f32 = 0.1;

/// What a [`VfxPlayer`] plays.
#[derive(Clone, Debug, Reflect)]
#[non_exhaustive]
pub enum VfxSource {
    /// A set of emitters built in code.
    Emitters(Handle<EmitterSet>),
    /// A [`Vfx`]: emitters, tracks, parameters, LOD (from code or a `.vfx.ron`).
    Vfx(Handle<Vfx>),
}

impl From<Handle<EmitterSet>> for VfxSource {
    fn from(h: Handle<EmitterSet>) -> Self {
        VfxSource::Emitters(h)
    }
}

impl From<Handle<Vfx>> for VfxSource {
    fn from(h: Handle<Vfx>) -> Self {
        VfxSource::Vfx(h)
    }
}

impl VfxSource {
    /// The key the emitter types of the source derive from (one set of types per source asset).
    fn key(&self) -> u64 {
        match self {
            Self::Emitters(h) => hash((0u8, h.id())),
            Self::Vfx(h) => hash((1u8, h.id())),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SetSource {
    Inline(Box<Emitter>),
    Named(EmitterType),
}

#[derive(Clone, Debug)]
pub(crate) struct SetEntry {
    pub(crate) name: String,
    pub(crate) source: SetSource,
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
    pub(crate) entries: Vec<SetEntry>,
}

impl EmitterSet {
    /// Replaces the spawners of the inline emitter `name` (a `Vfx` keeps its set in step with its
    /// emitters).
    pub(crate) fn set_inline_spawners(&mut self, name: &str, spawns: Vec<prism_particles::Spawn>) {
        for e in self.entries.iter_mut().filter(|e| e.name == name) {
            if let SetSource::Inline(em) = &mut e.source {
                em.set_spawners(spawns.clone());
            }
        }
    }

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
pub enum StopMode {
    /// No new spawns; the particles alive finish their lives (`Stopping`, then `Finished`).
    Graceful,
    /// Everything is cleared this frame (`Finished` at once).
    Immediate,
}

/// Where a [`VfxPlayer`] is in its life.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Default)]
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

/// A part of an effect that can be muted or soloed on one player: an emitter or a track, by name.
/// A track written without a name in a `.vfx.ron` list is `#<index>` (`#0`, `#1`, ..).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Reflect)]
pub enum VfxPart {
    /// An emitter (the name it has in the set or the `Vfx`).
    Emitter(String),
    /// A track.
    Track(String),
}

impl VfxPart {
    /// The emitter `name`.
    pub fn emitter(name: impl Into<String>) -> Self {
        Self::Emitter(name.into())
    }

    /// The track `name`.
    pub fn track(name: impl Into<String>) -> Self {
        Self::Track(name.into())
    }

    fn is_emitter(&self) -> bool {
        matches!(self, Self::Emitter(_))
    }

    fn name(&self) -> &str {
        match self {
            Self::Emitter(n) | Self::Track(n) => n,
        }
    }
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
///
/// # Reflection
///
/// `VfxPlayer` is `Reflect` and registered (`ReflectComponent`), so it is in BRP's
/// `registry.schema` and a scene or an editor can add and edit it: its source (a `Handle<Vfx>` or
/// a `Handle<EmitterSet>`), `looping`, `time_scale`, `paused`, `prewarm`, `params`, `named`,
/// `user`, `seed`, `state`, `clock` and the muted and soloed parts. What is not reflected is
/// runtime plumbing that a new player starts without: the typed parameter struct
/// ([`VfxParams`], a trait object), the pending stop, restart and seek requests, and the LOD and
/// "skipped" flags. A player made from a schema plays as a freshly made one does.
#[derive(Component, Clone, Debug, Reflect)]
#[reflect(Component)]
#[require(Transform)]
pub struct VfxPlayer {
    source: VfxSource,
    looping: bool,
    despawn: bool,
    time_scale: f32,
    paused: bool,
    prewarm: f32,
    params: [Vec4; 4],
    named: Vec<(String, ParamValue)>,
    /// A typed parameter struct ([`VfxParams`]); its values are the named ones' last word.
    /// Not reflected: a trait object.
    #[reflect(ignore)]
    typed: Option<Box<dyn ErasedParams>>,
    user: u32,
    seed: Option<u32>,
    state: VfxState,
    clock: f32,
    // The requests and flags below are runtime plumbing: a new player starts without them.
    #[reflect(ignore)]
    lod_culled: bool,
    #[reflect(ignore)]
    skipped: bool,
    #[reflect(ignore)]
    stop_req: Option<StopMode>,
    #[reflect(ignore)]
    restart_req: bool,
    #[reflect(ignore)]
    seek_req: Option<f32>,
    duration: Option<f32>,
    muted: Vec<VfxPart>,
    solo: Vec<VfxPart>,
}

impl VfxPlayer {
    /// A player of `source` (a `Handle<Vfx>` or a `Handle<EmitterSet>`). Plays once;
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
            named: Vec::new(),
            typed: None,
            user: 0,
            seed: None,
            state: VfxState::Playing,
            clock: 0.0,
            lod_culled: false,
            skipped: false,
            stop_req: None,
            restart_req: false,
            seek_req: None,
            duration: None,
            muted: Vec::new(),
            solo: Vec::new(),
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

    /// Plays the [`Vfx`] with its parameter `name` set to `value` (an `f32`, `Vec2`, `Vec3`,
    /// `Vec4`, `LinearRgba` or `Color`). The Vfx declares the parameters, their types and defaults;
    /// a name it does not have, or a value of another type, is reported once when the player
    /// starts and ignored. The values reach the shaders through the instance's four `vec4`s
    /// ([`Vfx::param_slots`]) and the tracks that read the parameter, per player.
    pub fn with_param(mut self, name: impl Into<String>, value: impl Into<ParamValue>) -> Self {
        self.set_named_param(name, value);
        self
    }

    /// Sets the named parameter while playing (see [`with_param`](Self::with_param)).
    pub fn set_named_param(&mut self, name: impl Into<String>, value: impl Into<ParamValue>) {
        let (name, value) = (name.into(), value.into());
        match self.named.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => self.named.push((name, value)),
        }
    }

    /// The value this player sets for the parameter `name`, if it sets one.
    pub fn named_param(&self, name: &str) -> Option<ParamValue> {
        self.named.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    /// Plays the [`Vfx`] with a typed parameter struct ([`VfxParams`]); change it later with
    /// [`params_mut`](Self::params_mut).
    pub fn with_params_of<T: VfxParams>(mut self, params: T) -> Self {
        self.typed = Some(Box::new(params));
        self
    }

    /// The player's typed parameters, to read and write in place:
    /// `player.params_mut::<ExplosionParams>().intensity = 3.0`. Starts from `T::default()` when
    /// the player has none, or has another type (which is replaced). The values reach the
    /// shaders and tracks the same frame, as the named parameters do.
    pub fn params_mut<T: VfxParams + Default>(&mut self) -> &mut T {
        let right_type = self.typed.as_ref().is_some_and(|t| t.as_any().is::<T>());
        if !right_type {
            self.typed = Some(Box::new(T::default()));
        }
        self.typed
            .as_mut()
            .and_then(|t| t.as_any_mut().downcast_mut::<T>())
            .expect("the typed parameters were just set to `T`")
    }

    /// The player's typed parameters, if it has some of type `T`.
    pub fn params_of<T: VfxParams>(&self) -> Option<&T> {
        self.typed
            .as_ref()
            .and_then(|t| t.as_any().downcast_ref::<T>())
    }

    /// Writes the typed parameters over the named ones.
    fn sync_typed(&mut self) {
        if let Some(t) = &self.typed {
            for (name, value) in t.named() {
                match self.named.iter_mut().find(|(n, _)| n == name) {
                    Some(slot) => {
                        if slot.1 != value {
                            slot.1 = value;
                        }
                    }
                    None => self.named.push((name.to_string(), value)),
                }
            }
        }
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

    /// Is it far enough from every camera to be switched off by the effect's `Lod::cull_distance`?
    pub fn is_lod_culled(&self) -> bool {
        self.lod_culled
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

    /// The effect's duration in seconds, once the player has started (`None` before, and for an
    /// effect with an unbounded spawner, which plays until it is stopped).
    pub fn duration(&self) -> Option<f32> {
        self.duration
    }

    /// The time scale ([`set_time_scale`](Self::set_time_scale)).
    pub fn time_scale(&self) -> f32 {
        self.time_scale
    }

    // ---- solo and mute (the inspector's timeline, and anything that wants to isolate a part) ----

    /// Mutes `part` on this player: a muted emitter spawns nothing and draws nothing (its live
    /// particles are hidden, not killed), a muted track does not fire. Only this player.
    pub fn mute(&mut self, part: VfxPart) {
        if !self.muted.contains(&part) {
            self.muted.push(part);
        }
    }

    /// Undoes [`mute`](Self::mute).
    pub fn unmute(&mut self, part: &VfxPart) {
        self.muted.retain(|p| p != part);
    }

    /// Is `part` muted (itself, not because something else is soloed)?
    pub fn is_muted(&self, part: &VfxPart) -> bool {
        self.muted.contains(part)
    }

    /// Solos `part`: while any part is soloed, only the soloed parts (emitters and tracks alike)
    /// play. A muted part stays off even when soloed.
    pub fn solo(&mut self, part: VfxPart) {
        if !self.solo.contains(&part) {
            self.solo.push(part);
        }
    }

    /// Undoes [`solo`](Self::solo).
    pub fn unsolo(&mut self, part: &VfxPart) {
        self.solo.retain(|p| p != part);
    }

    /// Is `part` soloed?
    pub fn is_soloed(&self, part: &VfxPart) -> bool {
        self.solo.contains(part)
    }

    /// Is any part soloed?
    pub fn has_solo(&self) -> bool {
        !self.solo.is_empty()
    }

    /// Clears every mute and every solo.
    pub fn clear_mutes(&mut self) {
        self.muted.clear();
        self.solo.clear();
    }

    /// Does `part` play, with the mutes and the solos?
    pub fn part_on(&self, part: &VfxPart) -> bool {
        !self.muted.contains(part) && (self.solo.is_empty() || self.solo.contains(part))
    }

    /// [`part_on`](Self::part_on) for an emitter, without allocating.
    pub(crate) fn emitter_on(&self, name: &str) -> bool {
        self.part_named_on(true, name)
    }

    /// [`part_on`](Self::part_on) for the track `index` (named `name`, or `#index`).
    pub(crate) fn track_on(&self, name: Option<&str>, index: usize) -> bool {
        if self.muted.is_empty() && self.solo.is_empty() {
            return true;
        }
        match name {
            Some(n) => self.part_named_on(false, n),
            None => self.part_named_on(false, &format!("#{index}")),
        }
    }

    fn part_named_on(&self, emitter: bool, name: &str) -> bool {
        if self.muted.is_empty() && self.solo.is_empty() {
            return true;
        }
        let is = |p: &VfxPart| p.is_emitter() == emitter && p.name() == name;
        !self.muted.iter().any(is) && (self.solo.is_empty() || self.solo.iter().any(is))
    }

    // ---- what the tracks read -------------------------------------------------------------

    pub(crate) fn source(&self) -> &VfxSource {
        &self.source
    }

    pub(crate) fn looping_flag(&self) -> bool {
        self.looping
    }

    pub(crate) fn vfx_handle(&self) -> Option<&Handle<Vfx>> {
        match &self.source {
            VfxSource::Vfx(h) => Some(h),
            _ => None,
        }
    }

    pub(crate) fn named_params(&self) -> &[(String, ParamValue)] {
        &self.named
    }

    pub(crate) fn lod_culled(&self) -> bool {
        self.lod_culled
    }

    pub(crate) fn is_prewarming(&self) -> bool {
        self.state == VfxState::Prewarming
    }

    pub(crate) fn is_looping(&self, vfx: &Vfx) -> bool {
        self.looping || vfx.is_looping()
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
    /// The key the player's emitter types derive from (see [`VfxSource::key`]).
    set_key: u64,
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

/// What a source's emitter types were defined from, to tell a hot reload that only touched live
/// settings (spawners, tracks, parameters) from one that rebuilds a type.
#[derive(Clone)]
pub(crate) struct DefinedEmitter {
    name: String,
    ty: EmitterType,
    /// `Emitter::structure_key` of the definition.
    key: u64,
    /// Does the type belong to the source (an inline emitter)? `emitter_of` types are shared and
    /// never removed by a reload.
    owned: bool,
    /// The `VfxQuality::budget_scale` the type was defined with.
    budget_scale: f32,
}

#[derive(Resource, Default)]
pub(crate) struct Runtimes {
    map: HashMap<Entity, Runtime>,
    plays: u32,
    /// `VfxSource::key` to the types defined for it.
    defined: HashMap<u64, Vec<DefinedEmitter>>,
}

impl Runtimes {
    /// The instances a player started, in the order of its emitters (empty before it started and
    /// after it finished).
    pub(crate) fn instance_ids(&self, player: Entity) -> Vec<InstanceId> {
        self.map
            .get(&player)
            .map(|rt| rt.instances.iter().map(|i| i.id).collect())
            .unwrap_or_default()
    }
}

pub(crate) fn build(app: &mut App) {
    if !app.is_plugin_added::<prism_asset::PrismReloadPlugin>() {
        app.add_plugins(prism_asset::PrismReloadPlugin);
    }
    app.init_asset::<EmitterSet>()
        .init_asset::<Vfx>()
        .add_systems(
            PostUpdate,
            report_vfx_reloads.after(bevy::asset::AssetEventSystems),
        )
        .init_resource::<Runtimes>()
        .init_resource::<VfxQuality>()
        .configure_sets(
            PreUpdate,
            VfxPlayerSystems::Players
                .after(ParticleSystems::Tick)
                .before(ParticleSystems::Init),
        )
        .add_systems(
            PreUpdate,
            (hot_reload, rebudget_idle_types, sync_typed_params, players)
                .chain()
                .in_set(VfxPlayerSystems::Players),
        )
        // `ParticleEmitter`s follow the quality setting too (they run between Tick and Init).
        .add_systems(
            PreUpdate,
            sync_emitter_quality.before(ParticleSystems::Tick),
        );
}

/// A `.vfx.ron` that was read again and replaced is a [`PrismAssetReloaded`] (a failed reload comes
/// from the asset server's failed-load message, in `prism_asset`).
fn report_vfx_reloads(
    mut events: MessageReader<AssetEvent<Vfx>>,
    server: Option<Res<AssetServer>>,
    mut out: MessageWriter<prism_asset::PrismAssetReloaded>,
) {
    let Some(server) = server else {
        return;
    };
    for e in events.read() {
        if let AssetEvent::Modified { id } = e
            && let Some(path) = server.get_path(*id)
        {
            out.write(prism_asset::PrismAssetReloaded::ok(
                path.path().to_string_lossy().replace('\\', "/"),
                prism_asset::PrismAssetKind::Vfx,
            ));
        }
    }
}

/// `VfxQuality::budget_scale` sizes an arena when its type is created, and an arena cannot grow or
/// shrink under live instances. So when the scale changes, the types of every Vfx that **no player
/// is playing** are removed and the next play defines them again at the new size (a type still in
/// use keeps its size until it is idle: a looping effect keeps the budget it started with).
fn rebudget_idle_types(
    quality: Res<VfxQuality>,
    mut commands: Commands,
    mut types: ResMut<ParticleTypes>,
    mut rts: ResMut<Runtimes>,
) {
    if rts.defined.is_empty() {
        return;
    }
    let scale = quality.budget_scale;
    let stale: Vec<u64> = rts
        .defined
        .iter()
        .filter(|(key, d)| {
            d.iter()
                .any(|d| d.owned && (d.budget_scale - scale).abs() > f32::EPSILON)
                && !rts.map.values().any(|rt| rt.set_key == **key)
        })
        .map(|(k, _)| *k)
        .collect();
    for key in stale {
        for d in rts.defined.remove(&key).into_iter().flatten() {
            if d.owned {
                types.remove(&d.ty, &mut commands);
            }
        }
    }
}

/// Writes every player's typed parameters ([`VfxParams`]) over its named ones, before the
/// players read them.
fn sync_typed_params(mut players: Query<&mut VfxPlayer>) {
    for mut p in &mut players {
        if p.bypass_change_detection().typed.is_some() {
            p.sync_typed();
        }
    }
}

/// Keeps the spawn multiplier of the `ParticleEmitter` entities equal to the VFX quality's.
fn sync_emitter_quality(
    quality: Res<VfxQuality>,
    mut emitters: ResMut<prism_particles::ParticleEmitterQuality>,
) {
    if quality.is_changed() || emitters.spawn_scale != quality.spawn_scale {
        emitters.set_if_neq(prism_particles::ParticleEmitterQuality {
            spawn_scale: quality.spawn_scale,
        });
    }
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
            SpawnKind::OnDeathOf { .. } | SpawnKind::OnCollisionOf { .. } => {}
            _ => end = end.max(s.ends_at()?),
        }
    }
    Some(end)
}

/// The arena instances a player started, in the order of its emitters (empty before it started and
/// after it finished): what a test reads their reports from (`ParticleTypes::report`).
pub fn player_instances(world: &World, player: Entity) -> Vec<InstanceId> {
    world
        .get_resource::<Runtimes>()
        .map(|r| r.instance_ids(player))
        .unwrap_or_default()
}

/// What `start` needs besides the set and the player.
struct StartInfo {
    /// The instance parameters the player starts with (named values already written in).
    params: [Vec4; 4],
    /// Multiplies the budget of the types this call defines (`VfxQuality::budget_scale`).
    budget_scale: f32,
    /// The least a spawner-derived duration may be (the end of the tracks).
    min_duration: f32,
    /// Each emitter's per-instance `#[param]` binds (`Vfx::instance_binds`), by entry.
    binds: Vec<Vec<(String, u32, u32)>>,
    /// The player's `RenderLayers` (layer 0 without one): the cameras that see its particles.
    layers: RenderLayers,
}

#[allow(clippy::too_many_arguments)]
fn start(
    entity: Entity,
    set: &EmitterSet,
    p: &VfxPlayer,
    xf: &GlobalTransform,
    types: &mut ParticleTypes,
    defined: &mut HashMap<u64, Vec<DefinedEmitter>>,
    set_key: u64,
    seed: u32,
    visible: bool,
    info: &StartInfo,
) -> Result<Runtime, StartError> {
    // Types: inline emitters are one type per (set, name).
    let mut keys: Vec<EmitterType> = Vec::new();
    // The budget scale each type already had (the ones this call defines get the current one).
    let had: Vec<(EmitterType, f32)> = defined
        .get(&set_key)
        .map(|v| v.iter().map(|d| (d.ty, d.budget_scale)).collect())
        .unwrap_or_default();
    for e in &set.entries {
        let key = match &e.source {
            SetSource::Inline(em) => {
                let key = EmitterType::derived(set_key, &e.name);
                if !types.is_defined(&key) {
                    let em = (**em).clone().scaled_budget(info.budget_scale);
                    if let Err(err) = types.define(&key, em) {
                        error!("VfxPlayer on {entity:?}, emitter `{}`: {err}", e.name);
                        return Err(StartError::UnknownType);
                    }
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
    // The module `#[param]`s a Vfx binds per instance (`<field>_for(in.instance)` in WESL).
    for (i, (e, k)) in set.entries.iter().zip(&keys).enumerate() {
        if matches!(e.source, SetSource::Inline(_))
            && let Some(b) = info.binds.get(i)
        {
            types.set_param_binds(k, b);
        }
    }
    // What was defined, for a hot reload to compare against.
    defined.insert(
        set_key,
        set.entries
            .iter()
            .zip(&keys)
            .map(|(e, k)| DefinedEmitter {
                name: e.name.clone(),
                ty: *k,
                key: types.emitter(k).map_or(0, Emitter::structure_key),
                owned: matches!(e.source, SetSource::Inline(_)),
                budget_scale: had
                    .iter()
                    .find(|(t, _)| t == k)
                    .map_or(info.budget_scale, |(_, s)| *s),
            })
            .collect(),
    );
    // Sub-emitter links.
    let mut parents: Vec<Option<usize>> = vec![None; keys.len()];
    for (i, key) in keys.iter().enumerate() {
        let Some(em) = types.emitter(key).cloned() else {
            continue;
        };
        for s in em.spawners() {
            let (parent, per_event, kind, what) = match s.kind() {
                SpawnKind::OnDeathOf { parent, per_death } => {
                    (parent, *per_death, EventKind::Death, "on_death_of")
                }
                SpawnKind::OnCollisionOf { parent, per_hit } => {
                    (parent, *per_hit, EventKind::Collision, "on_collision_of")
                }
                _ => continue,
            };
            match set.entries.iter().position(|e| &e.name == parent) {
                Some(pi) if pi != i => {
                    if types.link_parent_kind(key, &keys[pi], per_event, kind) {
                        parents[i] = Some(pi);
                    }
                }
                _ => error!(
                    "VfxPlayer on {entity:?}: emitter `{}` is `{what}(\"{parent}\")`, \
                     but the set has no other emitter of that name",
                    set.entries[i].name
                ),
            }
        }
    }
    let (duration, chain_lives) = timing(set, &keys, &parents, types, info.min_duration);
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
            params: info.params,
            user: p.user,
            seed: seed ^ (i as u32).wrapping_mul(0x9e37_79b9),
            extra_spawns: 0,
            spawn_scale: 1.0,
            layers: info.layers.clone(),
        };
        match types.start(key, input) {
            Ok(id) => instances.push(PlayerInstance {
                id,
                parent: parents[i],
                chain_life: chain_lives[i],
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
        set_key,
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

/// The duration of a source and the longest life after the end for each of its emitters (when every
/// emitter on the chain declared one): declared, or derived from the spawners (and, for a `Vfx`,
/// the end of its tracks).
fn timing(
    set: &EmitterSet,
    keys: &[EmitterType],
    parents: &[Option<usize>],
    types: &ParticleTypes,
    min_duration: f32,
) -> (Option<f32>, Vec<Option<f32>>) {
    let mut duration = set.duration;
    if duration.is_none() {
        let mut end = Some(0.0f32);
        for key in keys {
            end = match (end, types.emitter(key).and_then(spawn_end)) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        }
        duration = end.map(|d| d.max(min_duration));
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
    let lives = (0..keys.len()).map(|i| chain_life(&chain, i)).collect();
    (duration, lives)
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

/// Where a player is in the world **now**. A root entity's `GlobalTransform` is its `Transform` but
/// is only computed at the end of the frame, so on the frame a player is spawned (when its first
/// burst goes out) and after it moved it is a frame behind: a root's own `Transform` is used
/// instead. A child's comes from the propagation.
pub(crate) fn world_transform(
    global: &GlobalTransform,
    local: &Transform,
    has_parent: bool,
) -> GlobalTransform {
    if has_parent {
        *global
    } else {
        GlobalTransform::from(*local)
    }
}

enum Resolved<'a> {
    Loading,
    Failed,
    Ready(&'a EmitterSet, Option<&'a Vfx>),
}

/// The emitters a player's source gives, once they (and, for a `Vfx` loaded from a file, what it
/// loaded with it: textures, meshes) are there.
fn resolve<'a>(
    source: &VfxSource,
    sets: &'a Assets<EmitterSet>,
    vfxs: &'a Assets<Vfx>,
    server: Option<&AssetServer>,
) -> Resolved<'a> {
    match source {
        VfxSource::Emitters(h) => sets
            .get(h)
            .map_or(Resolved::Loading, |s| Resolved::Ready(s, None)),
        VfxSource::Vfx(h) => {
            // An asset loaded from a file waits for its dependencies; one added from code has no
            // load state and is ready as soon as it is in the assets.
            if let Some(server) = server {
                use bevy::asset::RecursiveDependencyLoadState as D;
                match server.get_recursive_dependency_load_state(h.id()) {
                    Some(D::Failed(_)) => return Resolved::Failed,
                    Some(D::NotLoaded | D::Loading) => return Resolved::Loading,
                    _ => {}
                }
            }
            vfxs.get(h).map_or(Resolved::Loading, |v| {
                Resolved::Ready(v.emitter_set(), Some(v))
            })
        }
    }
}

/// Reports (once, when a player starts) the named parameters the Vfx does not take.
fn check_named(entity: Entity, p: &VfxPlayer, vfx: &Vfx) {
    for (name, value) in &p.named {
        match vfx.params.iter().find(|d| d.name == *name) {
            None => {
                let mut msg = format!(
                    "VfxPlayer on {entity:?}: the Vfx has no parameter `{name}` (the value is ignored)"
                );
                if let Some(s) =
                    prism_shader::did_you_mean(name, vfx.params.iter().map(|d| d.name.as_str()))
                {
                    msg.push_str(&format!("; did you mean `{s}`?"));
                }
                warn!("{msg}");
            }
            Some(d) if d.default.ty() != value.ty() => warn!(
                "VfxPlayer on {entity:?}: parameter `{name}` is a {} in the Vfx, not a {} (the \
                 value is ignored)",
                d.default.ty().name(),
                value.ty().name()
            ),
            Some(_) => {}
        }
    }
}

/// What `players` reads of each player entity.
type PlayerItem = (
    Entity,
    &'static mut VfxPlayer,
    &'static GlobalTransform,
    &'static Transform,
    Has<ChildOf>,
    Option<&'static RenderLayers>,
);

/// Advances every player: starts new ones, handles the requests (stop, restart, seek), steps the
/// clock, feeds the instances and detects `Finished`.
#[allow(clippy::too_many_arguments)]
fn players(
    mut commands: Commands,
    time: Res<Time>,
    frame: Res<FrameCount>,
    sets: Res<Assets<EmitterSet>>,
    vfxs: Res<Assets<Vfx>>,
    server: Option<Res<AssetServer>>,
    quality: Res<VfxQuality>,
    cameras: Query<(&Camera, &GlobalTransform, Option<&Projection>)>,
    mut types: ResMut<ParticleTypes>,
    mut rts: ResMut<Runtimes>,
    mut removed: RemovedComponents<VfxPlayer>,
    mut q: Query<PlayerItem>,
) {
    let lod_cameras: Vec<LodCamera> = cameras
        .iter()
        .filter(|(c, _, _)| c.is_active)
        .map(|(_, g, p)| LodCamera::of(g, p))
        .collect();
    for e in removed.read() {
        if let Some(mut rt) = rts.map.remove(&e) {
            release_all(&mut rt, &mut types);
        }
    }
    let dt_frame = time.delta_secs().min(1.0 / 30.0);
    for (entity, mut p, gt, local, has_parent, layers) in &mut q {
        let xf = &world_transform(gt, local, has_parent);
        let layers = layers.cloned().unwrap_or_default();
        if p.state == VfxState::Finished && !p.restart_req {
            continue;
        }
        let set_key = p.source.key();
        // Start.
        if !rts.map.contains_key(&entity) || p.restart_req {
            let (set, vfx) = match resolve(&p.source, &sets, &vfxs, server.as_deref()) {
                Resolved::Loading => continue, // still loading
                Resolved::Failed => {
                    error!("VfxPlayer on {entity:?}: its Vfx failed to load, so nothing plays");
                    p.state = VfxState::Finished;
                    p.skipped = true;
                    p.restart_req = false;
                    if p.despawn {
                        commands.entity(entity).despawn();
                    }
                    continue;
                }
                Resolved::Ready(set, vfx) => (set, vfx),
            };
            if let Some(mut old) = rts.map.remove(&entity) {
                release_all(&mut old, &mut types);
            }
            rts.plays = rts.plays.wrapping_add(1);
            let seed = p.seed.unwrap_or_else(|| hash((entity, rts.plays)) as u32);
            let hidden = p.prewarm > 0.0;
            let mut params = p.params;
            if let Some(v) = vfx {
                check_named(entity, &p, v);
                ParamSet::resolve(&v.params, &p.named).write_slots(&v.params, &mut params);
            }
            let info = StartInfo {
                params,
                budget_scale: quality.budget_scale,
                min_duration: vfx.map_or(0.0, Vfx::track_end),
                binds: vfx.map_or(Vec::new(), |v| {
                    (0..v.emitters.len()).map(|i| v.instance_binds(i)).collect()
                }),
                layers: layers.clone(),
            };
            let started = start(
                entity,
                set,
                &p,
                xf,
                &mut types,
                &mut rts.defined,
                set_key,
                seed,
                !hidden,
                &info,
            );
            match started {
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
        // What a Vfx adds to the frame: its parameters in the instance slots, the quality and
        // LOD scales, and which emitters the quality level switches on.
        let vfx = match &p.source {
            VfxSource::Vfx(h) => vfxs.get(h),
            VfxSource::Emitters(_) => None,
        };
        let looping = p.looping || vfx.is_some_and(Vfx::is_looping);
        // The duration: loop, or stop spawning after this frame's spawns (a burst at the very end,
        // or at 0 of a zero-length set, still goes out).
        let mut ends = false;
        if matches!(p.state, VfxState::Playing | VfxState::Prewarming)
            && let Some(d) = rt.duration
            && rt.clock >= d
        {
            if looping && d > 0.0 {
                while rt.clock >= d {
                    rt.clock -= d;
                }
            } else {
                ends = true;
            }
        }
        p.clock = rt.clock;
        p.duration = rt.duration;
        let mut slots = p.params;
        let (mut spawn_scale, mut lod_culled) = (quality.spawn_scale, false);
        if let Some(v) = vfx {
            ParamSet::resolve(&v.params, &p.named).write_slots(&v.params, &mut slots);
            if v.lod.is_active() {
                let (scale, culled) = v.lod.evaluate(xf.translation(), &lod_cameras);
                spawn_scale *= scale;
                lod_culled = culled;
            }
        }
        p.lod_culled = lod_culled;
        // The instances.
        let input_time = rt.pending.map_or(rt.clock, |(clock, _, _)| clock);
        let spawning = matches!(p.state, VfxState::Playing | VfxState::Prewarming);
        let matrix = xf.to_matrix();
        // The names solo and mute refer to (only looked up when a player has any).
        let emitter_names: Vec<&str> = if p.muted.is_empty() && p.solo.is_empty() {
            Vec::new()
        } else {
            match &p.source {
                VfxSource::Vfx(h) => vfxs
                    .get(h)
                    .map(|v| v.emitters.iter().map(|(n, _)| n.as_str()).collect())
                    .unwrap_or_default(),
                VfxSource::Emitters(h) => sets
                    .get(h)
                    .map(|s| s.entries.iter().map(|e| e.name.as_str()).collect())
                    .unwrap_or_default(),
            }
        };
        for (i, pi) in rt.instances.iter_mut().enumerate() {
            if pi.lost {
                continue;
            }
            let enabled = !lod_culled
                && vfx
                    .and_then(|v| v.emitters.get(i))
                    .is_none_or(|(_, e)| quality.allows(e.min_quality))
                && emitter_names.get(i).is_none_or(|n| p.emitter_on(n));
            let input = InstanceInput {
                world_from_local: matrix,
                time: input_time,
                dt: step,
                paused: p.paused && rt.ff_left <= 0.0,
                spawning: spawning && enabled,
                visible: visible && enabled,
                params: slots,
                user: p.user,
                seed: rt.seed ^ (i as u32).wrapping_mul(0x9e37_79b9),
                extra_spawns: 0,
                spawn_scale,
                layers: layers.clone(),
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

// --------------------------------------------------------------------------------------------
// Hot reload
// --------------------------------------------------------------------------------------------

/// A `Vfx` changed (its `.vfx.ron` was edited, or code mutated the asset): keeps the live players
/// running when only what the arenas read every frame changed (spawners, `max_lifetime`, bounds,
/// the collision response, the duration, the tracks, the parameters, the LOD) and rebuilds the
/// types otherwise (a different module or capacity or budget, another renderer or material or
/// sort order). Module parameters, curves and gradients are the module assets' own and reload on
/// their own, with no respawn.
pub(crate) fn hot_reload(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<Vfx>>,
    vfxs: Res<Assets<Vfx>>,
    quality: Res<VfxQuality>,
    mut types: ResMut<ParticleTypes>,
    mut rts: ResMut<Runtimes>,
) {
    let ids: Vec<AssetId<Vfx>> = events
        .read()
        .filter_map(|e| match e {
            AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    for id in ids {
        let key = hash((1u8, id));
        let Some(old) = rts.defined.get(&key).cloned() else {
            continue; // never played: nothing is built yet
        };
        let Some(vfx) = vfxs.get(id) else { continue };
        let set = vfx.emitter_set();
        let same_shape = old.len() == set.entries.len()
            && old.iter().zip(&set.entries).all(|(d, e)| {
                d.name == e.name
                    && match &e.source {
                        SetSource::Inline(em) => {
                            d.owned
                                && d.key
                                    == (**em)
                                        .clone()
                                        .scaled_budget(quality.budget_scale)
                                        .structure_key()
                        }
                        SetSource::Named(_) => !d.owned,
                    }
            });
        if same_shape {
            for (i, (d, e)) in old.iter().zip(&set.entries).enumerate() {
                if let SetSource::Inline(em) = &e.source {
                    types.redefine_live(&d.ty, em);
                    types.set_param_binds(&d.ty, &vfx.instance_binds(i));
                }
            }
            // The live players take the new timing.
            let min = vfx.track_end();
            for rt in rts.map.values_mut().filter(|rt| rt.set_key == key) {
                let keys: Vec<EmitterType> =
                    rt.instances.iter().map(|i| i.id.emitter_type()).collect();
                let parents: Vec<Option<usize>> = rt.instances.iter().map(|i| i.parent).collect();
                let (duration, lives) = timing(set, &keys, &parents, &types, min);
                rt.duration = duration;
                for (pi, life) in rt.instances.iter_mut().zip(lives) {
                    pi.chain_life = life;
                }
            }
            info!("Vfx {id:?} reloaded: the live players keep their particles");
        } else {
            // A type changed under the players: they start over.
            let players: Vec<Entity> = rts
                .map
                .iter()
                .filter(|(_, rt)| rt.set_key == key)
                .map(|(e, _)| *e)
                .collect();
            for e in players {
                if let Some(mut rt) = rts.map.remove(&e) {
                    release_all(&mut rt, &mut types);
                }
            }
            for d in old.iter().filter(|d| d.owned) {
                types.remove(&d.ty, &mut commands);
            }
            rts.defined.remove(&key);
            info!("Vfx {id:?} reloaded: an emitter type changed, its players start over");
        }
    }
}

#[cfg(test)]
mod typed_params_tests {
    use super::*;

    #[derive(Clone, Default, Debug, PartialEq)]
    struct Blast {
        color: LinearRgba,
        intensity: f32,
    }

    impl VfxParams for Blast {
        fn named(&self) -> Vec<(&'static str, ParamValue)> {
            vec![
                ("color", self.color.into()),
                ("intensity", self.intensity.into()),
            ]
        }
    }

    #[derive(Clone, Default)]
    struct Other(f32);

    impl VfxParams for Other {
        fn named(&self) -> Vec<(&'static str, ParamValue)> {
            vec![("scale", self.0.into())]
        }
    }

    #[test]
    fn typed_parameters_become_named_ones_and_win_over_them() {
        let mut p = VfxPlayer::new(Handle::<Vfx>::default())
            .with_param("intensity", 1.0f32)
            .with_param("extra", 5.0f32)
            .with_params_of(Blast {
                color: LinearRgba::RED,
                intensity: 3.0,
            });
        // Nothing is written until the system syncs them (it runs every frame).
        assert_eq!(p.named_param("color"), None);
        p.sync_typed();
        assert_eq!(
            p.named_param("color"),
            Some(ParamValue::Color(LinearRgba::RED))
        );
        assert_eq!(p.named_param("intensity"), Some(ParamValue::Float(3.0)));
        assert_eq!(p.named_param("extra"), Some(ParamValue::Float(5.0)));

        // In place, through the struct.
        p.params_mut::<Blast>().intensity = 9.0;
        p.sync_typed();
        assert_eq!(p.named_param("intensity"), Some(ParamValue::Float(9.0)));
        assert_eq!(p.params_of::<Blast>().map(|b| b.intensity), Some(9.0));
        assert!(p.params_of::<Other>().is_none());
    }

    #[test]
    fn params_mut_starts_from_the_default_and_replaces_another_type() {
        let mut p = VfxPlayer::new(Handle::<Vfx>::default());
        assert_eq!(*p.params_mut::<Blast>(), Blast::default());
        p.params_mut::<Blast>().intensity = 2.0;
        assert_eq!(p.params_mut::<Blast>().intensity, 2.0, "kept between calls");
        p.params_mut::<Other>().0 = 4.0;
        assert!(p.params_of::<Blast>().is_none(), "another type replaces it");
        // A clone of the player keeps its typed parameters, and Debug shows them.
        let q = p.clone();
        assert_eq!(q.params_of::<Other>().map(|o| o.0), Some(4.0));
        assert!(format!("{q:?}").contains("scale"), "{q:?}");
    }
}
