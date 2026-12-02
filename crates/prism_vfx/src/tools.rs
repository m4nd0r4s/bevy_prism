//! What the tools (the inspector's VFX panel, a game's own debug HUD) need to know about the
//! effects that are alive, without touching the player's internals: [`VfxTools`] is a
//! [`SystemParam`] whose [`describe`](VfxTools::describe) gives a [`VfxModel`], a plain snapshot of
//!
//! - every [`VfxPlayer`]: its state and clock, its emitters (with their live counts and solo/mute
//!   flags), its tracks and its parameters;
//! - every [`ParticleEmitter`] entity;
//! - every emitter type with its dispatches, slices, saturation, collisions, events and grid
//!   (the numbers of [`ParticleDiagnostics`], [`TypeCounters`] and [`EventStats`]);
//! - which `Vfx` emitters, sets and entities use each **module asset** ([`ModuleUsage`]).
//!
//! Reading is free of side effects and costs nothing when nobody asks.

use bevy::asset::{AssetId, UntypedAssetId};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use prism_particles::{
    EventStats, ParticleDiagnostics, ParticleEmitter, ParticleEmitterState, ParticleTypes,
    TypeCounters, TypeDiagnostics,
};

use crate::params::ParamValue;
use crate::player::{EmitterSet, Runtimes, SetSource, VfxPart, VfxPlayer, VfxSource, VfxState};
use crate::tracks::Track;
use crate::vfx::Vfx;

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

/// The world a tool reads. See the [module](self).
#[derive(SystemParam)]
pub struct VfxTools<'w, 's> {
    players: Query<'w, 's, (Entity, &'static VfxPlayer, Option<&'static Name>)>,
    entities: Query<
        'w,
        's,
        (Entity, &'static ParticleEmitterState, Option<&'static Name>),
        With<ParticleEmitter>,
    >,
    vfxs: Res<'w, Assets<Vfx>>,
    sets: Res<'w, Assets<EmitterSet>>,
    types: Res<'w, ParticleTypes>,
    diag: Res<'w, ParticleDiagnostics>,
    rts: Res<'w, Runtimes>,
    server: Option<Res<'w, AssetServer>>,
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
    fn emitters_of(
        &self,
        source: &VfxSource,
    ) -> Vec<(String, Option<(&'static str, UntypedAssetId)>)> {
        let of = |entries: &[crate::player::SetEntry]| {
            entries
                .iter()
                .map(|e| {
                    let m = match &e.source {
                        SetSource::Inline(em) => Some((em.module_name(), em.module().id())),
                        SetSource::Named(t) => self.module_of(t),
                    };
                    (e.name.clone(), m)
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
                .map(|(i, (name, module))| {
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
            });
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
