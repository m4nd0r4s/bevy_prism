//! What the tools (the inspector's VFX panel, a game's own debug HUD) need to know about the
//! effects that are alive, without touching the player's internals: [`VfxTools`] is a
//! [`SystemParam`] whose [`describe`](VfxTools::describe) gives a [`VfxModel`], a plain snapshot of
//!
//! - every [`VfxPlayer`]: its state and clock, its emitters (with their live counts and solo/mute
//!   flags), its tracks and its parameters;
//! - every [`ParticleEmitter`] entity;
//! - every emitter type with its dispatches, slices, saturation, collisions, events and grid
//!   (the numbers of [`ParticleDiagnostics`], [`TypeCounters`] and [`EventStats`]);
//! - which `Vfx` emitters, sets and entities use each **module asset** ([`ModuleUsage`]);
//! - the **GPU time per stage** of each type ([`StageTimes`], from `PrismTimings`: see
//!   [`classify_node`] for which node is which stage).
//!
//! Reading is free of side effects and costs nothing when nobody asks.

use bevy::asset::{AssetId, UntypedAssetId};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use prism_compute::{PrismTimingSettings, PrismTimings};
use prism_particles::{
    EventStats, ParticleDiagnostics, ParticleEmitter, ParticleEmitterState, ParticleTypes,
    TypeCounters, TypeDiagnostics,
};

use crate::params::ParamValue;
use crate::player::{EmitterSet, Runtimes, SetSource, VfxPart, VfxPlayer, VfxSource, VfxState};
use crate::tracks::Track;
use crate::vfx::Vfx;

/// An emitter's name, its module (name and asset) and its spawners, as the player's source has them.
type EmitterSource = (
    String,
    Option<(&'static str, UntypedAssetId)>,
    Vec<prism_particles::Spawn>,
);

/// One emitter of a player.
#[derive(Clone, Debug)]
pub struct EmitterInfo {
    /// The name in the effect.
    pub name: String,
    /// The emitter type it runs on (a derived name like `embers#1a2b3c` for an inline emitter).
    pub ty: String,
    /// `ParticleModule::NAME` of its module.
    pub module: &'static str,
    /// The module asset (`None` for a named type that is not defined yet).
    pub module_asset: Option<UntypedAssetId>,
    /// The instance's row in its type's arena (a picked particle's `instance_row`), once started.
    pub row: Option<u32>,
    /// Live particles in this instance's slice (the latest readback; `None` before the first).
    pub alive: Option<u32>,
    /// Muted with [`VfxPlayer::mute`].
    pub muted: bool,
    /// Soloed with [`VfxPlayer::solo`].
    pub soloed: bool,
    /// Does it play now (mutes and solos taken into account)?
    pub on: bool,
    /// Its spawners, as the effect has them now (empty for a named type defined elsewhere).
    pub spawners: Vec<prism_particles::Spawn>,
}

/// One track of a player's effect.
#[derive(Clone, Debug)]
pub struct TrackInfo {
    /// The name in the file, or `#<index>` for an unnamed one (what [`VfxPart::Track`] takes).
    pub name: String,
    /// `Light`, `MeshFlash`, `Decal`, `PostPulse`, `CameraShake` or `Event` (the names a `.vfx.ron` uses).
    pub kind: &'static str,
    /// When it starts (s).
    pub at: f32,
    /// How long it lasts (s).
    pub length: f32,
    /// Muted.
    pub muted: bool,
    /// Soloed.
    pub soloed: bool,
    /// Does it play now?
    pub on: bool,
}

/// A named parameter of a player's effect.
#[derive(Clone, Debug)]
pub struct ParamInfo {
    /// Name.
    pub name: String,
    /// The effect's default.
    pub default: ParamValue,
    /// What the player uses (its own value, or the default).
    pub value: ParamValue,
}

/// One [`VfxPlayer`].
#[derive(Clone, Debug)]
pub struct PlayerInfo {
    /// The entity.
    pub entity: Entity,
    /// Its `Name`, or `player <entity>`.
    pub name: String,
    /// The `Vfx` it plays, if it plays one (not an [`EmitterSet`]).
    pub vfx: Option<AssetId<Vfx>>,
    /// The `.vfx.ron` path, or `(code) Vfx` / `(code) EmitterSet`.
    pub source: String,
    /// Its state.
    pub state: VfxState,
    /// Its clock (s).
    pub time: f32,
    /// The effect's duration, if it has one.
    pub duration: Option<f32>,
    /// Paused.
    pub paused: bool,
    /// Loops (its own or the effect's).
    pub looping: bool,
    /// Time scale.
    pub time_scale: f32,
    /// Switched off by the distance LOD.
    pub lod_culled: bool,
    /// Its emitters, in the effect's order.
    pub emitters: Vec<EmitterInfo>,
    /// Its tracks, in the effect's order.
    pub tracks: Vec<TrackInfo>,
    /// Its named parameters.
    pub params: Vec<ParamInfo>,
}

/// One [`ParticleEmitter`] entity.
#[derive(Clone, Debug)]
pub struct EntityEmitterInfo {
    /// The entity.
    pub entity: Entity,
    /// Its `Name`, or `emitter <entity>`.
    pub name: String,
    /// The emitter type.
    pub ty: String,
    /// `ParticleModule::NAME` of its module.
    pub module: &'static str,
    /// The module asset.
    pub module_asset: UntypedAssetId,
    /// Live particles in its slice (the latest readback).
    pub alive: Option<u32>,
}

/// One emitter type, with every number the arena has about it.
#[derive(Clone, Debug)]
pub struct TypeInfo {
    /// `ParticleModule::NAME` of its module.
    pub module: &'static str,
    /// Dispatches, slices, live counts, refusals, saturation.
    pub diag: TypeDiagnostics,
    /// Collisions, hits dropped or pending, parent events (`None` before the first readback).
    pub counters: Option<TypeCounters>,
    /// Typed events written, delivered and lost (`None` for a type without events).
    pub events: Option<EventStats>,
    /// The neighbours grid: `(cell size, cells per axis)`.
    pub grid: Option<(f32, u32)>,
    /// The type's event ring capacity (0 without typed events), and its hit buffer's.
    pub ring_capacity: u32,
    /// The hit buffer's capacity (collision events for sub-emitters).
    pub hit_capacity: u32,
    /// GPU time of the nodes that belong to this type (`None` while the timings are not
    /// measuring).
    pub gpu: Option<StageTimes>,
}

/// A stage of a particle frame, as the panel groups the GPU nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// The type's simulation: the spawns and the `update()` hooks run in the same dispatches (and
    /// a sub-emitter's event phase), named after the type.
    Update,
    /// The collision against the scene depth (per camera).
    Collide,
    /// The sort keys, the sort itself (`prism_std::sort`), the compaction after it and the ribbons'
    /// rekey.
    Sort,
    /// What turns the live particles into a draw: the unsorted build, the per-view build and the
    /// draw's own kernels.
    Draw,
    /// Bookkeeping: the frame's begin, the counters, the readback, the bounds and the grid, and the
    /// debug passes.
    Frame,
}

impl Stage {
    /// Every stage, in the order the panel lists them.
    pub const ALL: [Stage; 5] = [
        Stage::Update,
        Stage::Collide,
        Stage::Sort,
        Stage::Draw,
        Stage::Frame,
    ];

    /// The label the panel uses.
    pub fn label(self) -> &'static str {
        match self {
            Stage::Update => "spawn+update",
            Stage::Collide => "collide",
            Stage::Sort => "sort",
            Stage::Draw => "draw",
            Stage::Frame => "frame",
        }
    }
}

/// GPU time per [`Stage`], in milliseconds, summed over the nodes of the stage in the last
/// resolved frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StageTimes {
    /// [`Stage::Update`].
    pub update: f64,
    /// [`Stage::Collide`].
    pub collide: f64,
    /// [`Stage::Sort`].
    pub sort: f64,
    /// [`Stage::Draw`].
    pub draw: f64,
    /// [`Stage::Frame`].
    pub frame: f64,
}

impl StageTimes {
    /// The time of one stage.
    pub fn get(&self, stage: Stage) -> f64 {
        match stage {
            Stage::Update => self.update,
            Stage::Collide => self.collide,
            Stage::Sort => self.sort,
            Stage::Draw => self.draw,
            Stage::Frame => self.frame,
        }
    }

    fn add(&mut self, stage: Stage, ms: f64) {
        match stage {
            Stage::Update => self.update += ms,
            Stage::Collide => self.collide += ms,
            Stage::Sort => self.sort += ms,
            Stage::Draw => self.draw += ms,
            Stage::Frame => self.frame += ms,
        }
    }

    /// All the stages.
    pub fn total(&self) -> f64 {
        self.update + self.collide + self.sort + self.draw + self.frame
    }
}

/// Which stage a GPU node (a name in [`PrismTimings`]) belongs to, and which of `types` (pairs of
/// the type's name and its module's) own it: an empty list for a node that no type owns (the
/// radix sort, the frame's kernels). `None` for a node that is not the particles'.
///
/// The simulation dispatches are named after the **module** (`steady`), so every type of that
/// module owns the node (the caller splits its time between them); the per-view nodes are named
/// after the type (`prism_particles: steady#1a2b (view)`).
///
/// | Node | Stage |
/// |---|---|
/// | `<module>` (the simulation) and `particle_event_args` | [`Stage::Update`] |
/// | `particle_collide`, `prism_particles: <type> (collision)` | [`Stage::Collide`] |
/// | `particle_keys`, `prism_particles: <type> (keys)`, `prism_std::sort/..`, `particle_finish`, `particle_gather`, `particle_ribbon_collect`, `particle_ribbon_rekey` | [`Stage::Sort`] |
/// | `particle_build`, `particle_alive`, `prism_particles: <type> (view)`, `(view build)`, `(draw)` | [`Stage::Draw`] |
/// | the other `particle_*` kernels, `prism_particles: readback ..`, `(NaN check)`, `(picker)` | [`Stage::Frame`] |
pub fn classify_node(node: &str, types: &[(&str, &str)]) -> Option<(Vec<usize>, Stage)> {
    let owners = |name: &str| -> Vec<usize> {
        types
            .iter()
            .enumerate()
            .filter(|(_, (ty, module))| *ty == name || *module == name)
            .map(|(i, _)| i)
            .collect()
    };
    if let Some(rest) = node.strip_prefix("prism_particles: ") {
        if rest.starts_with("readback") {
            return Some((Vec::new(), Stage::Frame));
        }
        // `<type> (what)`: the type's name has no space, the suffix is in parentheses.
        let (ty, what) = rest.split_once(" (")?;
        let what = what.strip_suffix(')')?;
        let stage = match what {
            "collision" => Stage::Collide,
            "keys" => Stage::Sort,
            "view" | "view build" | "draw" => Stage::Draw,
            _ => Stage::Frame,
        };
        return Some((owners(ty), stage));
    }
    let own = owners(node);
    if !own.is_empty() {
        return Some((own, Stage::Update));
    }
    if node.starts_with("prism_std::sort/") {
        return Some((Vec::new(), Stage::Sort));
    }
    let stage = match node {
        "particle_event_args" => Stage::Update,
        "particle_collide" => Stage::Collide,
        "particle_keys"
        | "particle_finish"
        | "particle_gather"
        | "particle_ribbon_collect"
        | "particle_ribbon_rekey" => Stage::Sort,
        "particle_build" | "particle_alive" => Stage::Draw,
        n if n.starts_with("particle_") => Stage::Frame,
        _ => return None,
    };
    Some((Vec::new(), stage))
}

/// One number of a spawner the panel can edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpawnPart {
    /// The rate per second or per meter, or the children per death or per hit.
    Value,
    /// The time of burst `n` of a `Bursts` spawner (s).
    BurstTime(usize),
    /// The count of burst `n`.
    BurstCount(usize),
}

/// A short name of a spawner (`rate`, `bursts`, ..).
pub fn spawner_name(s: &prism_particles::Spawn) -> &'static str {
    use prism_particles::SpawnKind as K;
    match s.kind() {
        K::Rate(_) => "rate /s",
        K::PerMeter(_) => "per meter",
        K::Bursts(_) => "burst",
        K::OnDeathOf { .. } => "per parent death",
        K::OnCollisionOf { .. } => "per parent hit",
    }
}

/// The numbers of a spawner the panel can edit, with their labels.
pub fn spawner_parts(s: &prism_particles::Spawn) -> Vec<(SpawnPart, String)> {
    use prism_particles::SpawnKind as K;
    match s.kind() {
        K::Bursts(b) => b
            .iter()
            .enumerate()
            .flat_map(|(i, _)| {
                [
                    (SpawnPart::BurstTime(i), "at s".to_string()),
                    (SpawnPart::BurstCount(i), "count".to_string()),
                ]
            })
            .collect(),
        _ => vec![(SpawnPart::Value, spawner_name(s).to_string())],
    }
}

/// The current value of one number of a spawner.
pub fn spawner_value(s: &prism_particles::Spawn, part: SpawnPart) -> Option<f32> {
    use prism_particles::SpawnKind as K;
    match (s.kind(), part) {
        (K::Rate(v) | K::PerMeter(v), SpawnPart::Value) => Some(*v),
        (
            K::OnDeathOf { per_death: n, .. } | K::OnCollisionOf { per_hit: n, .. },
            SpawnPart::Value,
        ) => Some(*n as f32),
        (K::Bursts(b), SpawnPart::BurstTime(i)) => b.get(i).map(|x| x.0),
        (K::Bursts(b), SpawnPart::BurstCount(i)) => b.get(i).map(|x| x.1 as f32),
        _ => None,
    }
}

/// `s` with one number changed to `value` (a count is rounded and never negative, a rate or a
/// time never negative); its window and the rest are kept. `None` for a part the spawner lacks.
pub fn with_spawner_value(
    s: &prism_particles::Spawn,
    part: SpawnPart,
    value: f32,
) -> Option<prism_particles::Spawn> {
    use prism_particles::{Spawn, SpawnKind as K};
    if !value.is_finite() {
        return None;
    }
    let v = value.max(0.0);
    let n = v.round() as u32;
    let mut out = match (s.kind(), part) {
        (K::Rate(_), SpawnPart::Value) => Spawn::rate(v),
        (K::PerMeter(_), SpawnPart::Value) => Spawn::per_meter(v),
        (K::OnDeathOf { parent, .. }, SpawnPart::Value) => Spawn::on_death_of(parent.clone(), n),
        (K::OnCollisionOf { parent, .. }, SpawnPart::Value) => {
            Spawn::on_collision_of(parent.clone(), n)
        }
        (K::Bursts(b), SpawnPart::BurstTime(i)) if i < b.len() => {
            let mut b = b.clone();
            b[i].0 = v;
            Spawn::bursts(b)
        }
        (K::Bursts(b), SpawnPart::BurstCount(i)) if i < b.len() => {
            let mut b = b.clone();
            b[i].1 = n;
            Spawn::bursts(b)
        }
        _ => return None,
    };
    if let Some((a, b)) = s.window_range() {
        out = out.window(a, b);
    }
    Some(out)
}

/// Whether the GPU timings can be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuTimingState {
    /// `PrismTimingSettings::enabled` is off.
    #[default]
    Off,
    /// On, but the device has no timestamp queries.
    Unsupported,
    /// On, and the first frame has not resolved yet.
    Waiting,
    /// Measuring.
    On,
}

/// Who uses a module asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleUser {
    /// An emitter of a `Vfx` (from code or a `.vfx.ron`), and the players that play it.
    Vfx {
        /// The effect.
        vfx: AssetId<Vfx>,
        /// Its path, or `(code) Vfx`.
        label: String,
        /// The emitter's name in it.
        emitter: String,
        /// Players of that effect.
        players: Vec<Entity>,
    },
    /// An emitter of an [`EmitterSet`] and its players.
    Set {
        /// Its label.
        label: String,
        /// The emitter's name.
        emitter: String,
        /// Players of the set.
        players: Vec<Entity>,
    },
    /// A [`ParticleEmitter`] entity.
    Entity {
        /// The entity.
        entity: Entity,
        /// Its name.
        name: String,
    },
}

/// A module asset and everything that uses it.
#[derive(Clone, Debug)]
pub struct ModuleUsage {
    /// The module asset.
    pub module: UntypedAssetId,
    /// Its users.
    pub users: Vec<ModuleUser>,
}

/// What [`VfxTools::describe`] returns.
#[derive(Clone, Debug, Default)]
pub struct VfxModel {
    /// Every player, in entity order.
    pub players: Vec<PlayerInfo>,
    /// Every entity emitter.
    pub emitters: Vec<EntityEmitterInfo>,
    /// Every emitter type, in definition order.
    pub types: Vec<TypeInfo>,
    /// Who uses each module asset (assets with no user are not listed).
    pub usage: Vec<ModuleUsage>,
    /// Whether the GPU timings are measuring.
    pub gpu_state: GpuTimingState,
    /// GPU time of the nodes no type owns (the radix sort, the frame's kernels), when measuring.
    pub gpu_shared: Option<StageTimes>,
}

impl VfxModel {
    /// The player on `entity`.
    pub fn player(&self, entity: Entity) -> Option<&PlayerInfo> {
        self.players.iter().find(|p| p.entity == entity)
    }

    /// The users of the module asset `module`.
    pub fn users_of(&self, module: UntypedAssetId) -> &[ModuleUser] {
        self.usage
            .iter()
            .find(|u| u.module == module)
            .map_or(&[], |u| &u.users)
    }
}

/// Emitters of the game: not the editor's own.
type GameEmitter = (With<ParticleEmitter>, Without<prism_gpu::EditorOwned>);

/// The world a tool reads. See the [module](self).
#[derive(SystemParam)]
pub struct VfxTools<'w, 's> {
    // What the editor owns (`EditorOwned`) is not the game's effect.
    players: Query<
        'w,
        's,
        (Entity, &'static VfxPlayer, Option<&'static Name>),
        Without<prism_gpu::EditorOwned>,
    >,
    entities:
        Query<'w, 's, (Entity, &'static ParticleEmitterState, Option<&'static Name>), GameEmitter>,
    vfxs: Res<'w, Assets<Vfx>>,
    sets: Res<'w, Assets<EmitterSet>>,
    types: Res<'w, ParticleTypes>,
    diag: Res<'w, ParticleDiagnostics>,
    rts: Res<'w, Runtimes>,
    server: Option<Res<'w, AssetServer>>,
    timings: Option<Res<'w, PrismTimings>>,
    timing_settings: Option<Res<'w, PrismTimingSettings>>,
}

impl VfxTools<'_, '_> {
    fn vfx_label(&self, id: AssetId<Vfx>) -> String {
        self.server
            .as_ref()
            .and_then(|s| s.get_path(id))
            .map_or_else(|| "(code) Vfx".to_string(), |p| p.to_string())
    }

    fn set_label(&self, id: AssetId<EmitterSet>) -> String {
        self.server
            .as_ref()
            .and_then(|s| s.get_path(id))
            .map_or_else(|| "(code) EmitterSet".to_string(), |p| p.to_string())
    }

    /// The type's name as the diagnostics print it (`steady#1a2b`; a derived type has no name of
    /// its own).
    fn type_name(&self, ty: &prism_particles::EmitterType) -> String {
        self.types
            .types()
            .position(|t| t == ty)
            .and_then(|i| self.diag.types.get(i))
            .map_or_else(|| ty.name().to_string(), |d| d.name.clone())
    }

    fn module_of(
        &self,
        ty: &prism_particles::EmitterType,
    ) -> Option<(&'static str, UntypedAssetId)> {
        let e = self.types.emitter(ty)?;
        Some((e.module_name(), e.module().id()))
    }

    /// The names the emitters of a player's source have, with their module (an inline emitter's
    /// module comes from the emitter itself, a named type's from its definition).
    fn emitters_of(&self, source: &VfxSource) -> Vec<EmitterSource> {
        let of = |entries: &[crate::player::SetEntry]| {
            entries
                .iter()
                .map(|e| {
                    let (m, spawners) = match &e.source {
                        SetSource::Inline(em) => (
                            Some((em.module_name(), em.module().id())),
                            em.spawners().to_vec(),
                        ),
                        SetSource::Named(t) => (self.module_of(t), Vec::new()),
                    };
                    (e.name.clone(), m, spawners)
                })
                .collect()
        };
        match source {
            VfxSource::Vfx(h) => self
                .vfxs
                .get(h)
                .map(|v| of(&v.emitter_set().entries))
                .unwrap_or_default(),
            VfxSource::Emitters(h) => self.sets.get(h).map(|s| of(&s.entries)).unwrap_or_default(),
        }
    }

    /// A snapshot of every player, entity emitter and type, and of who uses which module asset.
    pub fn describe(&self) -> VfxModel {
        let mut model = VfxModel::default();

        // Players.
        let mut players: Vec<_> = self.players.iter().collect();
        players.sort_by_key(|(e, ..)| e.index());
        for (entity, p, name) in players {
            let source = p.source();
            let vfx = p.vfx_handle().and_then(|h| self.vfxs.get(h));
            let ids = self.rts.instance_ids(entity);
            let emitters = self
                .emitters_of(source)
                .into_iter()
                .enumerate()
                .map(|(i, (name, module, spawners))| {
                    let part = VfxPart::Emitter(name.clone());
                    let (module, module_asset) = match module {
                        Some((n, id)) => (n, Some(id)),
                        None => ("?", None),
                    };
                    let inst = ids.get(i);
                    EmitterInfo {
                        ty: inst.map_or_else(String::new, |id| self.type_name(&id.emitter_type())),
                        row: inst.map(|id| id.row()),
                        alive: inst
                            .and_then(|id| self.types.report(*id))
                            .and_then(|r| r.alive),
                        muted: p.is_muted(&part),
                        soloed: p.is_soloed(&part),
                        on: p.part_on(&part),
                        name,
                        module,
                        module_asset,
                        spawners,
                    }
                })
                .collect();
            let tracks = vfx
                .map(|v| {
                    v.tracks()
                        .iter()
                        .enumerate()
                        .map(|(i, t)| track_info(p, i, t))
                        .collect()
                })
                .unwrap_or_default();
            let params = vfx
                .map(|v| {
                    v.params()
                        .iter()
                        .map(|d| ParamInfo {
                            name: d.name.clone(),
                            default: d.default,
                            value: p
                                .named_param(&d.name)
                                .filter(|v| v.ty() == d.default.ty())
                                .unwrap_or(d.default),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let (vfx_id, source_label) = match source {
                VfxSource::Vfx(h) => (Some(h.id()), self.vfx_label(h.id())),
                VfxSource::Emitters(h) => (None, self.set_label(h.id())),
            };
            model.players.push(PlayerInfo {
                entity,
                name: name.map_or_else(|| format!("player {entity}"), |n| n.to_string()),
                vfx: vfx_id,
                source: source_label,
                state: p.state(),
                time: p.time(),
                duration: p.duration(),
                paused: p.is_paused(),
                looping: p.looping_flag() || vfx.is_some_and(Vfx::is_looping),
                time_scale: p.time_scale(),
                lod_culled: p.is_lod_culled(),
                emitters,
                tracks,
                params,
            });
        }

        // Entity emitters.
        let mut entities: Vec<_> = self.entities.iter().collect();
        entities.sort_by_key(|(e, ..)| e.index());
        for (entity, state, name) in entities {
            let Some((module, module_asset)) = self.module_of(&state.ty) else {
                continue;
            };
            model.emitters.push(EntityEmitterInfo {
                entity,
                name: name.map_or_else(|| format!("emitter {entity}"), |n| n.to_string()),
                ty: self.type_name(&state.ty),
                module,
                module_asset,
                alive: self.types.report(state.instance).and_then(|r| r.alive),
            });
        }

        // Types.
        for (ty, d) in self.types.types().copied().zip(&self.diag.types) {
            let Some(e) = self.types.emitter(&ty) else {
                continue;
            };
            let buffers = self.types.buffers(&ty);
            model.types.push(TypeInfo {
                module: e.module_name(),
                diag: d.clone(),
                counters: self.types.counters(&ty),
                events: e
                    .module_info()
                    .has_event
                    .then(|| self.types.event_stats(&ty))
                    .flatten(),
                grid: buffers.and_then(|b| b.grid()),
                ring_capacity: buffers.map_or(0, |b| b.event_ring().2),
                hit_capacity: buffers.map_or(0, |b| b.hit_capacity()),
                gpu: None,
            });
        }

        // GPU time per stage.
        model.gpu_state = match (&self.timing_settings, &self.timings) {
            (Some(s), Some(t)) if s.enabled => match t.supported {
                Some(false) => GpuTimingState::Unsupported,
                Some(true) if !t.nodes.is_empty() => GpuTimingState::On,
                _ => GpuTimingState::Waiting,
            },
            _ => GpuTimingState::Off,
        };
        if model.gpu_state == GpuTimingState::On
            && let Some(t) = &self.timings
        {
            let names: Vec<(&str, &str)> = model
                .types
                .iter()
                .map(|i| (i.diag.name.as_str(), i.module))
                .collect();
            let mut per_type = vec![StageTimes::default(); names.len()];
            let mut shared = StageTimes::default();
            for n in &t.nodes {
                match classify_node(&n.name, &names) {
                    Some((owners, stage)) if !owners.is_empty() => {
                        // The types of one module share the node: split it evenly.
                        let each = n.gpu_ms / owners.len() as f64;
                        for i in owners {
                            per_type[i].add(stage, each);
                        }
                    }
                    Some((_, stage)) => shared.add(stage, n.gpu_ms),
                    None => {}
                }
            }
            for (i, times) in model.types.iter_mut().zip(per_type) {
                i.gpu = Some(times);
            }
            model.gpu_shared = Some(shared);
        }

        // Who uses which module asset.
        let mut usage: Vec<ModuleUsage> = Vec::new();
        let mut add = |module: UntypedAssetId, user: ModuleUser| match usage
            .iter_mut()
            .find(|u| u.module == module)
        {
            Some(u) => u.users.push(user),
            None => usage.push(ModuleUsage {
                module,
                users: vec![user],
            }),
        };
        let mut vfxs: Vec<_> = self.vfxs.iter().collect();
        vfxs.sort_by_key(|(id, _)| format!("{id:?}"));
        for (id, v) in vfxs {
            let label = self.vfx_label(id);
            for (name, e) in v.emitters() {
                let players = self
                    .players
                    .iter()
                    .filter(|(_, p, _)| p.vfx_handle().is_some_and(|h| h.id() == id))
                    .map(|(e, ..)| e)
                    .collect();
                add(
                    e.emitter().module().id(),
                    ModuleUser::Vfx {
                        vfx: id,
                        label: label.clone(),
                        emitter: name.to_string(),
                        players,
                    },
                );
            }
        }
        let mut sets: Vec<_> = self.sets.iter().collect();
        sets.sort_by_key(|(id, _)| format!("{id:?}"));
        for (id, s) in sets {
            let label = self.set_label(id);
            for e in &s.entries {
                let module = match &e.source {
                    SetSource::Inline(em) => Some(em.module().id()),
                    SetSource::Named(t) => self.module_of(t).map(|(_, m)| m),
                };
                let Some(module) = module else { continue };
                let players = self
                    .players
                    .iter()
                    .filter(
                        |(_, p, _)| matches!(p.source(), VfxSource::Emitters(h) if h.id() == id),
                    )
                    .map(|(e, ..)| e)
                    .collect();
                add(
                    module,
                    ModuleUser::Set {
                        label: label.clone(),
                        emitter: e.name.clone(),
                        players,
                    },
                );
            }
        }
        for e in &model.emitters {
            add(
                e.module_asset,
                ModuleUser::Entity {
                    entity: e.entity,
                    name: e.name.clone(),
                },
            );
        }
        model.usage = usage;
        model
    }
}

fn track_info(p: &VfxPlayer, index: usize, t: &Track) -> TrackInfo {
    let name = t
        .common()
        .name
        .clone()
        .unwrap_or_else(|| format!("#{index}"));
    let part = VfxPart::Track(name.clone());
    TrackInfo {
        kind: t.kind_name(),
        at: t.at(),
        length: t.length(),
        muted: p.is_muted(&part),
        soloed: p.is_soloed(&part),
        on: p.part_on(&part),
        name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The node names of a real frame (`vfx_trails` with `PRISM_GPU_TIMINGS_NODES=1`).
    const NODES: &[&str] = &[
        "particle_begin",
        "trail_sparks",
        "debris",
        "plume",
        "wisp",
        "particle_build",
        "particle_alive",
        "particle_ribbon_collect",
        "particle_finish",
        "prism_std::sort/setup",
        "prism_std::sort/scatter",
        "particle_ribbon_rekey",
        "particle_gather",
        "prism_particles: plume (view)",
    ];

    #[test]
    fn a_spawner_number_is_read_and_replaced_without_losing_the_rest() {
        use prism_particles::Spawn;
        let r = Spawn::rate(20.0).window(0.5, 2.0);
        assert_eq!(spawner_value(&r, SpawnPart::Value), Some(20.0));
        let r2 = with_spawner_value(&r, SpawnPart::Value, 35.5).unwrap();
        assert_eq!(r2, Spawn::rate(35.5).window(0.5, 2.0), "the window stays");
        assert_eq!(
            with_spawner_value(&r, SpawnPart::Value, -4.0).unwrap(),
            Spawn::rate(0.0).window(0.5, 2.0)
        );
        assert_eq!(with_spawner_value(&r, SpawnPart::Value, f32::NAN), None);
        assert_eq!(
            with_spawner_value(&r, SpawnPart::BurstCount(0), 3.0),
            None,
            "a rate has no burst"
        );

        let b = Spawn::bursts([(0.5, 4), (1.0, 8)]);
        assert_eq!(
            spawner_parts(&b).iter().map(|p| p.0).collect::<Vec<_>>(),
            [
                SpawnPart::BurstTime(0),
                SpawnPart::BurstCount(0),
                SpawnPart::BurstTime(1),
                SpawnPart::BurstCount(1)
            ]
        );
        assert_eq!(spawner_value(&b, SpawnPart::BurstCount(1)), Some(8.0));
        let b2 = with_spawner_value(&b, SpawnPart::BurstCount(1), 11.6).unwrap();
        assert_eq!(
            b2,
            Spawn::bursts([(0.5, 4), (1.0, 12)]),
            "a count is rounded"
        );
        let b3 = with_spawner_value(&b, SpawnPart::BurstTime(0), 1.5).unwrap();
        assert_eq!(
            b3,
            Spawn::bursts([(1.0, 8), (1.5, 4)]),
            "bursts stay in time order"
        );
        assert_eq!(with_spawner_value(&b, SpawnPart::BurstTime(5), 1.0), None);

        let d = Spawn::on_death_of("parent", 3);
        assert_eq!(spawner_value(&d, SpawnPart::Value), Some(3.0));
        assert_eq!(
            with_spawner_value(&d, SpawnPart::Value, 5.0).unwrap(),
            Spawn::on_death_of("parent", 5)
        );
        let c = Spawn::on_collision_of("rain", 2);
        assert_eq!(
            with_spawner_value(&c, SpawnPart::Value, 0.4).unwrap(),
            Spawn::on_collision_of("rain", 0)
        );
        assert_eq!(spawner_name(&Spawn::per_meter(2.0)), "per meter");
    }

    #[test]
    fn nodes_are_classified_by_stage_and_owner() {
        // (type, module): `plume` is a module with two types; the others one each.
        let types = [
            ("trail_sparks", "trail_sparks"),
            ("debris", "debris"),
            ("plume#1", "plume"),
            ("plume#2", "plume"),
            ("wisp", "wisp"),
        ];
        let of = |n: &str| classify_node(n, &types);
        assert_eq!(of("debris"), Some((vec![1], Stage::Update)));
        assert_eq!(
            of("plume"),
            Some((vec![2, 3], Stage::Update)),
            "the types of a module share its node"
        );
        assert_eq!(of("particle_begin"), Some((vec![], Stage::Frame)));
        assert_eq!(of("particle_build"), Some((vec![], Stage::Draw)));
        assert_eq!(of("particle_alive"), Some((vec![], Stage::Draw)));
        assert_eq!(of("particle_finish"), Some((vec![], Stage::Sort)));
        assert_eq!(of("particle_gather"), Some((vec![], Stage::Sort)));
        assert_eq!(of("particle_ribbon_rekey"), Some((vec![], Stage::Sort)));
        assert_eq!(of("prism_std::sort/scatter"), Some((vec![], Stage::Sort)));
        assert_eq!(of("particle_collide"), Some((vec![], Stage::Collide)));
        assert_eq!(
            of("prism_particles: plume#2 (view)"),
            Some((vec![3], Stage::Draw))
        );
        assert_eq!(
            of("prism_particles: debris (collision)"),
            Some((vec![1], Stage::Collide))
        );
        assert_eq!(
            of("prism_particles: wisp (keys)"),
            Some((vec![4], Stage::Sort))
        );
        assert_eq!(
            of("prism_particles: wisp (view build)"),
            Some((vec![4], Stage::Draw))
        );
        assert_eq!(
            of("prism_particles: wisp (NaN check)"),
            Some((vec![4], Stage::Frame))
        );
        assert_eq!(
            of("prism_particles: readback (counters and typed events)"),
            Some((vec![], Stage::Frame))
        );
        // Not the particles' nodes.
        assert_eq!(of("grass_blades"), None);
        assert_eq!(
            of("prism_particles: ghost (draw)"),
            Some((vec![], Stage::Draw)),
            "an unknown type is shared"
        );
    }

    #[test]
    fn every_node_of_a_real_frame_is_a_particle_node_and_stage_times_add_up() {
        let types = [
            ("trail_sparks", "trail_sparks"),
            ("debris", "debris"),
            ("plume", "plume"),
            ("wisp", "wisp"),
        ];
        let mut t = StageTimes::default();
        for n in NODES {
            let (_, stage) = classify_node(n, &types).unwrap_or_else(|| panic!("{n}"));
            t.add(stage, 1.0);
        }
        assert_eq!(t.total(), NODES.len() as f64);
        assert_eq!(t.get(Stage::Update), 4.0);
        assert_eq!(Stage::ALL.map(|s| t.get(s)).iter().sum::<f64>(), t.total());
        assert!(Stage::ALL.iter().all(|s| !s.label().is_empty()));
    }
}
