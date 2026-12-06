//! The VFX panel (V6, `docs/vfx-particles-proposal.md` §4.1): the effects and emitters that are
//! alive, with
//!
//! - a **timeline** on the selected effect: play, pause, step, restart and a scrub slider
//!   (`VfxPlayer::seek`; every player of the same effect follows when "all players" is on);
//! - **solo and mute** per emitter and per track (`VfxPlayer::mute` / `solo`);
//! - the effect's **parameters**, edited live per player;
//! - the **numbers** of each emitter type: dispatches, slices, live and drawn, budget saturation
//!   (with a warning), collisions, hits dropped, events written, delivered and lost, the grid;
//! - **module usage**: which effects, sets and entities use each module asset, with a button to
//!   edit the asset in the Particles panel;
//! - the **particle picker** (a click on the scene) and the **NaN/Inf check** of every attribute
//!   (`prism_particles::debug`, the `debug` feature the inspector turns on);
//! - **save-back**: the module edits of the effect's file, written with
//!   [`prism_vfx::save::save_vfx`] (minimal diffs, `inherits:` kept).
//!
//! Like every panel, the controls send commands ([`VfxPanelCommand`]) and the tests and the
//! example scripts use the same messages. The model is read each frame from
//! [`VfxTools`] into [`VfxSnapshot`]; a read-only system fills it and
//! an ordinary system builds and syncs the widgets from it, so a widget is only rebuilt when the
//! structure of what it shows changes.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bevy::asset::{AssetId, UntypedAssetId};
use bevy::camera::RenderTarget;
use bevy::feathers::controls::NumberInputValue;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui_widgets::{Activate, SliderValue, ValueChange};
use bevy::window::PrimaryWindow;
use prism_inspector_core::{UndoOp, UndoScope, UndoStack};
use prism_particles::debug::{
    ParticleDebug, ParticleNanReport, ParticlePick, PickRequest, PickedParticle,
};
use prism_particles::{ColliderShape, ForceKind, ParticleCollider, ParticleLayers};
use prism_vfx::tools::{
    GpuTimingState, ModuleUser, PlayerInfo, SpawnPart, Stage, StageTimes, TypeInfo, VfxModel,
    VfxTools, spawner_parts, spawner_value, with_spawner_value,
};
use prism_vfx::{ParamValue, Vfx, VfxPart, VfxPlayer};

use super::pixel::cursor_to_pixel;
use super::{InspectorUi, InspectorUiCommand, Panel, clear, fill_list, kv};
use crate::theme::{default_color, token};
use crate::widgets::color_picker::{ColorChange, ColorPicker, spawn_color_picker};
use crate::widgets::controls::{button, checkbox, number, slider};
use crate::widgets::style::{InspectorFonts, TextStyle, column, row, text};
use crate::widgets::vec_input::{VecChange, VecInput, spawn_vec_input};
use crate::widgets::{VirtualTable, VirtualTableData};

/// What the panel is set to.
#[derive(Resource, Debug)]
pub struct VfxPanelState {
    /// Timeline, solo, mute and parameters apply to every player of the selected effect, not only
    /// the selected one ("all instances of the selected system follow it").
    pub all_players: bool,
    /// Draw the particle colliders and force fields as gizmos in the scene.
    pub gizmos: bool,
    /// Hide every mesh that is not a particle draw (and show them again when it is switched
    /// off): what the overdraw view needs to count particles only.
    pub particles_only: bool,
    /// The next click on the scene picks a particle.
    pub pick_armed: bool,
    /// The result of the last save, or the last thing that went wrong.
    pub status: String,
    /// Loop the timeline over `loop_from..loop_to` seconds: when the selected effect (and the
    /// other players of it, with [`all_players`](Self::all_players)) reaches the end of the range
    /// while playing, it seeks back to the start.
    pub loop_on: bool,
    /// Start of the looped range (s).
    pub loop_from: f32,
    /// End of the looped range (s).
    pub loop_to: f32,
    /// An edit changed what is unsaved: the next frame refreshes the markers instead of waiting
    /// for the next twelfth frame.
    pub(crate) unsaved_stale: bool,
}

/// Seconds one "step frame" moves the timeline: one frame of the fixed 60 Hz step the examples and
/// the tests run on. A forward seek this short is exactly one simulation step.
pub const FRAME_STEP: f32 = 1.0 / 60.0;

impl Default for VfxPanelState {
    fn default() -> Self {
        Self {
            all_players: true,
            gizmos: false,
            particles_only: false,
            pick_armed: false,
            status: String::new(),
            loop_on: false,
            loop_from: 0.0,
            loop_to: 1.0,
            unsaved_stale: false,
        }
    }
}

/// A row of the list: a player or an entity emitter.
#[derive(Clone, Copy, Debug)]
pub struct VfxRow {
    /// The entity.
    pub entity: Entity,
    /// A `VfxPlayer` (`true`) or a `ParticleEmitter`.
    pub player: bool,
}

/// What the panel reads each frame (filled by a system of the panel).
#[derive(Resource, Default, Debug)]
pub struct VfxSnapshot {
    /// The effects, emitters, types and module usage.
    pub model: VfxModel,
    /// The list's rows.
    pub rows: Vec<VfxRow>,
    /// The latest NaN/Inf report.
    pub nan: ParticleNanReport,
    /// The picked particle, if any.
    pub picked: Option<PickedParticle>,
    /// A pick request is on its way.
    pub searching: bool,
    /// Particle picks that found nothing.
    pub misses: u32,
    /// Module fields of each saved `Vfx` that differ from its file (`emitter.field`), refreshed a
    /// few times a second.
    pub unsaved: HashMap<AssetId<Vfx>, Vec<String>>,
    /// Per type, the share of its budget that held live particles over the last
    /// [`HISTORY_FRAMES`] frames (0 to 1, oldest first).
    pub history: HashMap<String, VecDeque<f32>>,
    /// The colliders and force fields of the scene (what the gizmos draw).
    pub world: Vec<WorldObject>,
    /// Frames the colliders still flash after the types counted a new collision (the counters
    /// are per type, so the flash is not attributed to one collider).
    pub hit_flash: u8,
    /// Collisions the types had counted when the panel last looked, to see when new ones come.
    hits_seen: u64,
}

/// Frames of budget use the panel keeps per type.
pub const HISTORY_FRAMES: usize = 120;
/// Frames the colliders flash after a collision is counted.
pub const HIT_FLASH_FRAMES: u8 = 8;

/// A collider or force field of the scene, as the panel's world list and the gizmos show it.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldObject {
    /// The entity.
    pub entity: Entity,
    /// Its `Name`, or `collider <entity>` / `field <entity>`.
    pub name: String,
    /// A short description of the shape or the kind of field.
    pub what: String,
    /// The layers it is on.
    pub layers: ParticleLayers,
    /// A collider's `tag` (what an `on_collide` hook reads); `None` for a force field.
    pub tag: Option<u32>,
    /// A container collider (particles are kept inside it).
    pub inverted: bool,
    /// Where it is (m).
    pub position: Vec3,
    /// Its measured velocity (m/s), from its position in the previous frame: 0 for a still object
    /// and for a jump over 10 m (a teleport), as the collision pass reads it.
    pub velocity: Vec3,
}

/// A jump this long between frames is a teleport, not a speed (the collision pass's rule).
const TELEPORT_M: f32 = 10.0;

/// The color a collider or force field is drawn in: by **layer**, so objects that interact with
/// the same emitters share a color. Everything-layers (the default) is the neutral cyan of a
/// collider (orange for a field); otherwise the lowest layer picks a hue, so layer 0 is not layer
/// 1 and a collider on two layers shows the lower one.
pub fn layer_color(layers: ParticleLayers, field: bool) -> Color {
    if layers == ParticleLayers::ALL {
        return if field {
            default_color(&token::VIZ_FIELD)
        } else {
            default_color(&token::VIZ_COLLIDER)
        };
    }
    if layers.0 == 0 {
        return default_color(&token::VIZ_NO_LAYER);
    }
    let n = layers.0.trailing_zeros();
    // A spread of hues that keeps neighbouring layers apart.
    let hue = (n as f32 * 137.5) % 360.0;
    Color::hsl(hue, 0.85, if field { 0.62 } else { 0.55 })
}

/// A collider's or field's line in the world list.
pub fn world_line(o: &WorldObject) -> String {
    let layers = if o.layers == ParticleLayers::ALL {
        "all layers".to_string()
    } else {
        let on: Vec<String> = (0..32)
            .filter(|n| o.layers.0 & (1 << n) != 0)
            .map(|n| n.to_string())
            .collect();
        format!("layer {}", on.join("+"))
    };
    let mut s = format!("{} · {} · {layers}", o.name, o.what);
    if let Some(t) = o.tag {
        s.push_str(&format!(" · tag {t}"));
    }
    if o.inverted {
        s.push_str(" · container");
    }
    let speed = o.velocity.length();
    if speed > 0.01 {
        s.push_str(&format!(" · moving {speed:.2} m/s"));
    }
    s
}

/// What the controls ask for (and what the tests and scripts send).
#[derive(Message, Clone, Debug, PartialEq)]
pub enum VfxPanelCommand {
    /// Play (`true`) or pause the selected effect.
    Play(bool),
    /// Start the selected effect over.
    Restart,
    /// Go to a time (pauses: the timeline shows that moment).
    Seek(f32),
    /// Pause and move by this many seconds (through a seek: see the guide for its coarseness).
    Step(f32),
    /// Pause and advance exactly one frame ([`FRAME_STEP`], 1/60 s): one simulation step. Forward
    /// only (stepping back is a seek into the past, which replays in steps of up to 0.1 s).
    StepFrame,
    /// Set the range the timeline loops over (it keeps its bounds while the loop is off). `to` is
    /// kept at least a frame after `from`.
    LoopBounds(f32, f32),
    /// Switch the timeline's range loop on or off.
    Loop(bool),
    /// Solo (`true`) or un-solo a part.
    Solo(VfxPart, bool),
    /// Mute (`true`) or unmute a part.
    Mute(VfxPart, bool),
    /// Set a named parameter.
    SetParam(String, ParamValue),
    /// Make the selected player's current value of a parameter the effect's **default** (the
    /// `Vfx` asset changes: every player that has not set its own value takes it, and "Save"
    /// writes it to `params:` of the `.vfx.ron`).
    SetParamDefault(String),
    /// Change one number of one spawner of an emitter of the selected effect (its `Vfx` asset: the
    /// live players take the new schedule with no restart, and "Save" writes `spawn:`).
    SetSpawner {
        /// The emitter's name in the effect.
        emitter: String,
        /// Which of its spawners.
        index: usize,
        /// Which number of the spawner.
        part: SpawnPart,
        /// The new value.
        value: f32,
    },
    /// A command that belongs to a gesture (a drag on a slider): while it is open
    /// (`is_final == false`) the edits of the same spawner number or parameter are **one undo
    /// step**. `SetParam` and `SetSpawner` coalesce; any other command is applied as it is.
    Gesture {
        /// The command.
        command: Box<VfxPanelCommand>,
        /// `false` while the gesture goes on.
        is_final: bool,
    },
    /// Apply timeline, solo, mute and parameters to every player of the effect.
    AllPlayers(bool),
    /// The next click on the scene picks a particle.
    ArmPicker(bool),
    /// Pick the particle under `pixel` (physical pixels from the top left of the camera's
    /// viewport): what a click does.
    PickAt {
        /// The camera.
        camera: Entity,
        /// The pixel.
        pixel: Vec2,
    },
    /// Forget the picked particle.
    ClearPick,
    /// Pause the player that owns the picked particle (and select it).
    FreezePicked,
    /// The NaN/Inf check of every particle attribute.
    NanCheck(bool),
    /// With the check: repair and paint what it finds magenta.
    HighlightNan(bool),
    /// Draw colliders and force fields.
    Gizmos(bool),
    /// Hide everything that is not a particle (see [`VfxPanelState::particles_only`]).
    ParticlesOnly(bool),
    /// Save the module edits of the selected effect to its `.vfx.ron`.
    Save,
    /// Open the module asset in the Particles panel.
    EditModule(UntypedAssetId),
}

// ---- markers of the widgets that change every frame -----------------------------------------

/// The timeline's scrub slider.
#[derive(Component)]
pub struct TimeSlider;
/// The text next to the timeline.
#[derive(Component)]
pub struct TimeText;
/// A checkbox of the debug section, kept in step with [`ParticleDebug`] and [`VfxPanelState`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugToggle {
    /// The NaN check.
    Nan,
    /// Repair and paint what the check finds.
    Highlight,
    /// Colliders and force fields as gizmos.
    Gizmos,
    /// Only the particles are drawn.
    ParticlesOnly,
}
/// The play/pause button.
#[derive(Component)]
pub struct PlayButton;
/// A solo or mute checkbox.
#[derive(Component, Clone, Debug)]
pub struct PartToggle {
    /// The part.
    pub part: VfxPart,
    /// Solo (`true`) or mute.
    pub solo: bool,
}
/// A line of an emitter or a track (its live count).
#[derive(Component, Clone, Debug)]
pub struct PartText(pub VfxPart);
/// A control of a named parameter.
#[derive(Component, Clone, Debug)]
pub struct ParamControl {
    /// The parameter.
    pub name: String,
    /// Which channel of a color or vector (`usize::MAX`: the whole control).
    pub channel: usize,
}
/// A number of a spawner (kept in step with the effect by `sync_spawn_controls`).
#[derive(Component, Clone, Debug)]
pub struct SpawnControl {
    /// The emitter's name.
    pub emitter: String,
    /// Which spawner.
    pub index: usize,
    /// Which number.
    pub part: SpawnPart,
}
/// The default of a parameter, shown next to its control.
#[derive(Component, Clone, Debug)]
pub struct ParamDefaultText(pub String);
/// The numbers of an emitter type (updated every frame).
#[derive(Component, Clone, Debug)]
pub struct TypeText(pub String);
/// The picked particle's attributes.
#[derive(Component)]
pub struct PickedText;
/// The NaN report's text.
#[derive(Component)]
pub struct NanText;
/// The save line (unsaved fields and the last result).
#[derive(Component)]
pub struct SaveText;
/// The state line (state, clock, looping).
#[derive(Component)]
pub struct StateText;
/// A text of the VFX panel that `update_extra_texts` keeps in step with the model.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraText {
    /// The GPU time shared by all types (the sort, the frame's kernels).
    Gpu,
    /// The colliders and force fields of the scene.
    World,
}

/// The users of a module asset as text, with the player to select when the user is played.
/// `(line, player)`. Shared with the Particles panel.
pub fn usage_lines(model: &VfxModel, module: UntypedAssetId) -> Vec<(String, Option<Entity>)> {
    model
        .users_of(module)
        .iter()
        .map(|u| match u {
            ModuleUser::Vfx {
                label,
                emitter,
                players,
                ..
            } => (
                format!(
                    "{}: `{emitter}`, {} player{}",
                    label.rsplit('/').next().unwrap_or(label),
                    players.len(),
                    if players.len() == 1 { "" } else { "s" }
                ),
                players.first().copied(),
            ),
            ModuleUser::Set {
                label,
                emitter,
                players,
            } => (
                format!(
                    "{}: `{emitter}`, {} player{}",
                    label.rsplit('/').next().unwrap_or(label),
                    players.len(),
                    if players.len() == 1 { "" } else { "s" }
                ),
                players.first().copied(),
            ),
            ModuleUser::Entity { entity, name } => {
                (format!("entity emitter `{name}`"), Some(*entity))
            }
        })
        .collect()
}

fn state_name(s: prism_vfx::VfxState) -> &'static str {
    match s {
        prism_vfx::VfxState::Prewarming => "seeking",
        prism_vfx::VfxState::Playing => "playing",
        prism_vfx::VfxState::Stopping => "stopping",
        prism_vfx::VfxState::Finished => "finished",
    }
}

// ---- systems ---------------------------------------------------------------------------------

/// Reads the effects into [`VfxSnapshot`].
pub(crate) fn collect(
    tools: VfxTools,
    nan: Option<Res<ParticleNanReport>>,
    pick: Option<Res<ParticlePick>>,
    mut snap: ResMut<VfxSnapshot>,
) {
    let model = tools.describe();
    let mut rows: Vec<VfxRow> = model
        .players
        .iter()
        .map(|p| VfxRow {
            entity: p.entity,
            player: true,
        })
        .collect();
    rows.extend(model.emitters.iter().map(|e| VfxRow {
        entity: e.entity,
        player: false,
    }));
    // Budget use over time, and new collisions.
    for t in &model.types {
        let h = snap.history.entry(t.diag.name.clone()).or_default();
        h.push_back(t.diag.alive as f32 / t.diag.budget.max(1) as f32);
        while h.len() > HISTORY_FRAMES {
            h.pop_front();
        }
    }
    let live: Vec<&str> = model.types.iter().map(|t| t.diag.name.as_str()).collect();
    snap.history.retain(|k, _| live.contains(&k.as_str()));
    let hits: u64 = model
        .types
        .iter()
        .filter_map(|t| t.counters)
        .map(|c| c.collisions as u64)
        .sum();
    snap.hit_flash = if hits > snap.hits_seen {
        HIT_FLASH_FRAMES
    } else {
        snap.hit_flash.saturating_sub(1)
    };
    snap.hits_seen = hits;
    snap.model = model;
    snap.rows = rows;
    if let Some(n) = nan
        && snap.nan != *n
    {
        snap.nan = n.clone();
    }
    if let Some(p) = pick {
        snap.picked = p.picked.clone();
        snap.searching = p.is_searching();
        snap.misses = p.misses;
    }
}

/// The texts that read the snapshot's GPU times and world list.
pub(crate) fn update_extra_texts(
    snap: Res<VfxSnapshot>,
    mut texts: Query<(&mut Text, &ExtraText)>,
) {
    for (mut t, which) in &mut texts {
        let s = match which {
            ExtraText::Gpu => match snap.model.gpu_state {
                GpuTimingState::Off => {
                    "GPU time per stage: the GPU timings are off (the inspector turns them on)"
                        .to_string()
                }
                GpuTimingState::Unsupported => {
                    "this device has no GPU timestamp queries".to_string()
                }
                GpuTimingState::Waiting => "GPU timings: waiting for the first frame".to_string(),
                GpuTimingState::On => snap.model.gpu_shared.map_or_else(String::new, |g| {
                    format!("GPU shared by all types: {}", gpu_line(&g))
                }),
            },
            ExtraText::World => {
                if snap.world.is_empty() {
                    "none in the scene (a `ParticleCollider` or `ForceField` entity)".to_string()
                } else {
                    snap.world
                        .iter()
                        .map(world_line)
                        .collect::<Vec<_>>()
                        .join("\n")
                }
            }
        };
        set_text_one(&mut t, s);
    }
}

/// Keeps the spawner numbers and the shown parameter defaults in step with the effect (an edit
/// made by code shows up; a control being dragged is not fought, since an edit writes the same
/// value first).
pub(crate) fn sync_spawn_controls(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    snap: Res<VfxSnapshot>,
    controls: Query<(Entity, &SpawnControl, &NumberInputValue)>,
    mut defaults: Query<(&mut Text, &ParamDefaultText)>,
) {
    let Some(p) = selected(&ui, &snap).and_then(|r| snap.model.player(r.entity)) else {
        return;
    };
    for (e, c, shown) in &controls {
        let live = p
            .emitters
            .iter()
            .find(|x| x.name == c.emitter)
            .and_then(|x| x.spawners.get(c.index))
            .and_then(|s| spawner_value(s, c.part));
        if let (Some(live), NumberInputValue::F32(shown)) = (live, shown)
            && (round3(live) - shown).abs() > 1e-6
        {
            commands
                .entity(e)
                .try_insert(NumberInputValue::F32(round3(live)));
        }
    }
    for (mut t, d) in &mut defaults {
        if let Some(pi) = p.params.iter().find(|x| x.name == d.0) {
            let s = if pi.value == pi.default {
                "= default".to_string()
            } else {
                format!("default {}", param_text(&pi.default))
            };
            set_text_one(&mut t, s);
        }
    }
}

/// A parameter value as short text.
fn param_text(v: &ParamValue) -> String {
    match v {
        ParamValue::Float(x) => format!("{x:.3}"),
        ParamValue::Vec2(x) => format!("({:.2}, {:.2})", x.x, x.y),
        ParamValue::Vec3(x) => format!("({:.2}, {:.2}, {:.2})", x.x, x.y, x.z),
        ParamValue::Vec4(x) => format!("({:.2}, {:.2}, {:.2}, {:.2})", x.x, x.y, x.z, x.w),
        ParamValue::Color(c) => format!(
            "rgba({:.2}, {:.2}, {:.2}, {:.2})",
            c.red, c.green, c.blue, c.alpha
        ),
    }
}

/// Reads the colliders and force fields into the snapshot, measuring how fast each moves.
pub(crate) fn collect_world(
    colliders: Query<(Entity, &ParticleCollider, &GlobalTransform, Option<&Name>)>,
    fields: Query<(
        Entity,
        &prism_particles::ForceField,
        &GlobalTransform,
        Option<&Name>,
    )>,
    time: Res<Time>,
    mut previous: Local<HashMap<Entity, Vec3>>,
    mut snap: ResMut<VfxSnapshot>,
) {
    let dt = time.delta_secs();
    let mut now: HashMap<Entity, Vec3> = HashMap::new();
    let mut world: Vec<WorldObject> = Vec::new();
    let mut velocity = |e: Entity, pos: Vec3| -> Vec3 {
        now.insert(e, pos);
        match previous.get(&e) {
            Some(prev) if dt > 0.0 && prev.distance(pos) < TELEPORT_M => (pos - *prev) / dt,
            _ => Vec3::ZERO,
        }
    };
    for (e, c, gt, name) in &colliders {
        let pos = gt.translation();
        world.push(WorldObject {
            entity: e,
            name: name.map_or_else(|| format!("collider {e}"), |n| n.to_string()),
            what: match c.shape {
                ColliderShape::Sphere { radius } => format!("sphere {radius:.2} m"),
                ColliderShape::Cuboid { half_extents } => {
                    format!(
                        "box {:.2}x{:.2}x{:.2} m",
                        half_extents.x * 2.0,
                        half_extents.y * 2.0,
                        half_extents.z * 2.0
                    )
                }
                ColliderShape::Capsule {
                    radius,
                    half_length,
                } => {
                    format!("capsule r {radius:.2} m, {:.2} m long", half_length * 2.0)
                }
                ColliderShape::Plane => "plane".to_string(),
            },
            layers: c.layers,
            tag: Some(c.tag),
            inverted: c.inverted,
            position: pos,
            velocity: velocity(e, pos),
        });
    }
    for (e, f, gt, name) in &fields {
        let pos = gt.translation();
        world.push(WorldObject {
            entity: e,
            name: name.map_or_else(|| format!("field {e}"), |n| n.to_string()),
            what: format!(
                "{} {:.2}{}",
                match f.kind {
                    ForceKind::Wind => "wind",
                    ForceKind::Point => "point field",
                    ForceKind::Vortex => "vortex",
                },
                f.strength,
                f.radius
                    .map_or(String::new(), |r| format!(" within {r:.1} m"))
            ),
            layers: f.layers,
            tag: None,
            inverted: false,
            position: pos,
            velocity: velocity(e, pos),
        });
    }
    world.sort_by_key(|o| o.entity.index());
    *previous = now;
    if snap.world != world {
        snap.world = world;
    }
}

/// Refreshes the unsaved lists a few times a second (it reads the files).
pub(crate) fn refresh_unsaved(world: &mut World, mut frame: Local<u32>) {
    *frame += 1;
    let forced = std::mem::take(&mut world.resource_mut::<VfxPanelState>().unsaved_stale);
    if !forced && !(*frame).is_multiple_of(12) {
        return;
    }
    let ids: Vec<AssetId<Vfx>> = world
        .resource::<VfxSnapshot>()
        .model
        .players
        .iter()
        .filter_map(|p| p.vfx)
        .collect();
    let mut out = HashMap::new();
    for id in ids {
        if out.contains_key(&id) {
            continue;
        }
        if let Ok(list) = prism_vfx::save::unsaved_modules(world, id) {
            out.insert(id, list);
        }
    }
    let mut snap = world.resource_mut::<VfxSnapshot>();
    if snap.unsaved != out {
        snap.unsaved = out;
    }
}

/// The selected row's entity, falling back to the first.
fn selected(ui: &InspectorUi, snap: &VfxSnapshot) -> Option<VfxRow> {
    ui.vfx
        .and_then(|e| snap.rows.iter().find(|r| r.entity == e))
        .or(snap.rows.first())
        .copied()
}

/// Row `row` of the list activated: selects that entity.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let e = world
        .get_resource::<VfxSnapshot>()
        .and_then(|s| s.rows.get(row as usize))
        .map(|r| r.entity);
    if let Some(e) = e {
        world.write_message(InspectorUiCommand::SelectVfx(e));
    }
}

/// What the structure of the detail pane depends on: when it changes, the pane is rebuilt.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Shape {
    selected: Option<Entity>,
    emitters: Vec<(String, Option<u32>)>,
    /// Per emitter, the kind and number of parts of each spawner (the controls depend on them).
    spawners: Vec<(String, Vec<usize>)>,
    tracks: Vec<String>,
    params: Vec<(String, u8)>,
    types: Vec<String>,
    duration: Option<u32>,
    file: bool,
}

fn shape_of(row: Option<VfxRow>, snap: &VfxSnapshot) -> Shape {
    let Some(row) = row else {
        return Shape {
            selected: None,
            emitters: vec![],
            spawners: vec![],
            tracks: vec![],
            params: vec![],
            types: vec![],
            duration: None,
            file: false,
        };
    };
    let model = &snap.model;
    match model.player(row.entity) {
        Some(p) => Shape {
            selected: Some(row.entity),
            emitters: p
                .emitters
                .iter()
                .map(|e| (e.name.clone(), e.module_asset.map(|_| 1)))
                .collect(),
            spawners: p
                .emitters
                .iter()
                .map(|e| {
                    (
                        e.name.clone(),
                        e.spawners.iter().map(|s| spawner_parts(s).len()).collect(),
                    )
                })
                .collect(),
            tracks: p.tracks.iter().map(|t| t.name.clone()).collect(),
            params: p
                .params
                .iter()
                .map(|d| (d.name.clone(), d.default.ty() as u8))
                .collect(),
            types: p.emitters.iter().map(|e| e.ty.clone()).collect(),
            duration: p.duration.map(|d| (d * 100.0) as u32),
            file: p.vfx.is_some_and(|v| snap.unsaved.contains_key(&v)),
        },
        None => Shape {
            selected: Some(row.entity),
            emitters: vec![],
            spawners: vec![],
            tracks: vec![],
            params: vec![],
            types: model
                .emitters
                .iter()
                .filter(|e| e.entity == row.entity)
                .map(|e| e.ty.clone())
                .collect(),
            duration: None,
            file: false,
        },
    }
}

fn section(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, title: &str) {
    commands.spawn((
        Node {
            margin: UiRect::top(Val::Px(8.0)),
            ..default()
        },
        text(fonts, title.to_string(), TextStyle::Header),
        ChildOf(parent),
    ));
}

fn line(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..row(8.0)
            },
            ChildOf(parent),
        ))
        .id()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    snap: Res<VfxSnapshot>,
    state: Res<VfxPanelState>,
    fonts: Res<InspectorFonts>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut built: Local<Option<Shape>>,
    mut epoch: Local<u32>,
    mut texts: UpdateTexts,
    mut toggles: Query<(Entity, &PartToggle, Has<Checked>)>,
    debug_toggles: Query<(Entity, &DebugToggle, Has<Checked>)>,
    debug: Option<Res<ParticleDebug>>,
    mut sliders: Query<(Entity, &SliderValue, Has<bevy::ui::Pressed>), With<TimeSlider>>,
    params: Query<(Entity, &ParamControl, &NumberInputValue)>,
    mut pickers: Query<(Entity, &ParamControl, &mut ColorPicker)>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Vfx), ui.details(Panel::Vfx)) else {
        return;
    };
    if ui.rebuilt(Panel::Vfx, &mut epoch) {
        *built = None;
    }
    let rows = snap
        .rows
        .iter()
        .map(|r| {
            if r.player {
                snap.model.player(r.entity).map_or_else(Vec::new, |p| {
                    vec![
                        p.name.clone(),
                        "player".into(),
                        state_name(p.state).into(),
                        format!("{:.2}", p.time),
                    ]
                })
            } else {
                snap.model
                    .emitters
                    .iter()
                    .find(|e| e.entity == r.entity)
                    .map_or_else(Vec::new, |e| {
                        vec![
                            e.name.clone(),
                            "emitter".into(),
                            format!("{} live", e.alive.unwrap_or(0)),
                            String::new(),
                        ]
                    })
            }
        })
        .collect();
    fill_list(&mut tables, list, rows);

    let row = selected(&ui, &snap);
    let shape = shape_of(row, &snap);
    if built.as_ref() != Some(&shape) {
        clear(&mut commands, &children, detail);
        match row {
            Some(r) => build_detail(&mut commands, &fonts, detail, r, &snap, &state),
            None => {
                commands.spawn((
                    text(
                        &fonts,
                        "No effect is playing: add a `VfxPlayer` (or a `ParticleEmitter`) and \
                         PrismVfxPlugin.",
                        TextStyle::Dim,
                    ),
                    ChildOf(detail),
                ));
            }
        }
        *built = Some(shape);
        return;
    }
    let Some(row) = row else { return };
    let player = snap.model.player(row.entity);

    // ---- model -> widgets ----------------------------------------------------------------
    if let Some(p) = player {
        let line = format!(
            "{} · {:.2}{} s · {}{}{}",
            state_name(p.state),
            p.time,
            p.duration.map_or(String::new(), |d| format!(" / {d:.2}")),
            if p.looping { "looping" } else { "once" },
            if p.paused { " · paused" } else { "" },
            if p.lod_culled {
                " · culled by LOD"
            } else {
                ""
            },
        );
        let line = if state.loop_on {
            format!(
                "{line} · loop {:.2}..{:.2} s",
                state.loop_from, state.loop_to
            )
        } else {
            line
        };
        set_text(&mut texts.state, line);
        set_text(
            &mut texts.time,
            format!(
                "{:.2} s{}",
                p.time,
                p.duration.map_or(String::new(), |d| format!(" / {d:.2} s"))
            ),
        );
        for (e, s, pressed) in &mut sliders {
            if !pressed && (s.0 - p.time).abs() > 1e-3 {
                commands.entity(e).insert(SliderValue(p.time));
            }
        }
        for (e, t, checked) in &mut toggles {
            let on = p
                .emitters
                .iter()
                .find(|x| VfxPart::Emitter(x.name.clone()) == t.part)
                .map(|x| if t.solo { x.soloed } else { x.muted })
                .or_else(|| {
                    p.tracks
                        .iter()
                        .find(|x| VfxPart::Track(x.name.clone()) == t.part)
                        .map(|x| if t.solo { x.soloed } else { x.muted })
                })
                .unwrap_or(false);
            if on != checked {
                if on {
                    commands.entity(e).insert(Checked);
                } else {
                    commands.entity(e).remove::<Checked>();
                }
            }
        }
        for (mut t, part) in &mut texts.parts {
            let s = match &part.0 {
                VfxPart::Emitter(n) => p.emitters.iter().find(|e| &e.name == n).map(|e| {
                    format!(
                        "{} live{}",
                        e.alive.map_or("?".to_string(), |a| a.to_string()),
                        if e.on { "" } else { " · off" }
                    )
                }),
                VfxPart::Track(n) => p.tracks.iter().find(|x| &x.name == n).map(|x| {
                    format!(
                        "{:.2}..{:.2} s{}",
                        x.at,
                        x.at + x.length,
                        if x.on { "" } else { " · off" }
                    )
                }),
            };
            if let Some(s) = s {
                set_text_one(&mut t, s);
            }
        }
        // Parameters changed elsewhere (a script, the game).
        for (e, c, n) in &params {
            if let (Some(pi), NumberInputValue::F32(shown)) =
                (p.params.iter().find(|d| d.name == c.name), n)
                && let Some(v) = pi.value.as_f32()
                && (shown - round3(v)).abs() > 1e-6
            {
                commands
                    .entity(e)
                    .try_insert(NumberInputValue::F32(round3(v)));
            }
        }
        for (e, c, mut picker) in &mut pickers {
            if let Some(pi) = p.params.iter().find(|d| d.name == c.name)
                && let ParamValue::Color(col) = pi.value
            {
                picker.sync(&mut commands, e, col);
            }
        }
    }
    for (e, t, checked) in &debug_toggles {
        let on = match t {
            DebugToggle::Nan => debug.as_ref().is_some_and(|d| d.nan),
            DebugToggle::Highlight => debug.as_ref().is_some_and(|d| d.highlight_nan),
            DebugToggle::Gizmos => state.gizmos,
            DebugToggle::ParticlesOnly => state.particles_only,
        };
        if on != checked {
            if on {
                commands.entity(e).insert(Checked);
            } else {
                commands.entity(e).remove::<Checked>();
            }
        }
    }
    // The numbers of the types of the selection.
    let wanted: Vec<&TypeInfo> = match player {
        Some(p) => p
            .emitters
            .iter()
            .filter_map(|e| snap.model.types.iter().find(|t| t.diag.name == e.ty))
            .collect(),
        None => snap
            .model
            .emitters
            .iter()
            .filter(|e| e.entity == row.entity)
            .filter_map(|e| snap.model.types.iter().find(|t| t.diag.name == e.ty))
            .collect(),
    };
    for (mut t, tt) in &mut texts.types {
        if let Some(info) = wanted.iter().find(|i| i.diag.name == tt.0) {
            let mut text = type_lines(info);
            if let Some(h) = snap.history.get(&tt.0) {
                text.push('\n');
                text.push_str(&history_line(h, 24));
            }
            set_text_one(&mut t, text);
        }
    }
    set_text(&mut texts.nan, nan_text(&snap));
    set_text(&mut texts.picked, picked_text(&snap, &state));
    let unsaved = player
        .and_then(|p| p.vfx)
        .and_then(|v| snap.unsaved.get(&v));
    let s = match unsaved {
        Some(u) if !u.is_empty() => format!("* unsaved: {}", u.join(", ")),
        Some(_) => "saved: the file is what the effect plays".to_string(),
        None => "no file (built in code): use \"Save as\" in the Particles panel".to_string(),
    };
    set_text(&mut texts.save, s);
}

fn round3(v: f32) -> f32 {
    (v * 1e3).round() / 1e3
}

/// The text widgets that change every frame.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct UpdateTexts<'w, 's> {
    state: Query<'w, 's, &'static mut Text, (With<StateText>, Without<TimeText>)>,
    time: Query<'w, 's, &'static mut Text, (With<TimeText>, Without<StateText>)>,
    parts: Query<
        'w,
        's,
        (&'static mut Text, &'static PartText),
        (Without<StateText>, Without<TimeText>, Without<TypeText>),
    >,
    types: Query<
        'w,
        's,
        (&'static mut Text, &'static TypeText),
        (Without<StateText>, Without<TimeText>, Without<PartText>),
    >,
    picked: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<PickedText>,
            Without<NanText>,
            Without<SaveText>,
            Without<StateText>,
            Without<TimeText>,
            Without<PartText>,
            Without<TypeText>,
        ),
    >,
    nan: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<NanText>,
            Without<PickedText>,
            Without<SaveText>,
            Without<StateText>,
            Without<TimeText>,
            Without<PartText>,
            Without<TypeText>,
        ),
    >,
    save: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<SaveText>,
            Without<PickedText>,
            Without<NanText>,
            Without<StateText>,
            Without<TimeText>,
            Without<PartText>,
            Without<TypeText>,
        ),
    >,
}

fn set_text(q: &mut Query<&mut Text, impl bevy::ecs::query::QueryFilter>, s: String) {
    if let Ok(mut t) = q.single_mut() {
        set_text_one(&mut t, s);
    }
}

fn set_text_one(t: &mut Text, s: String) {
    if t.0 != s {
        t.0 = s;
    }
}

/// A line of GPU times: each stage that took time, in ms (`spawn+update 0.32 · draw 0.05 ms`).
pub fn gpu_line(g: &StageTimes) -> String {
    let parts: Vec<String> = Stage::ALL
        .iter()
        .filter(|s| g.get(**s) > 0.0005)
        .map(|s| format!("{} {:.3}", s.label(), g.get(*s)))
        .collect();
    if parts.is_empty() {
        "0 ms".to_string()
    } else {
        format!("{} ms", parts.join(" · "))
    }
}

/// The history of a type's budget use as a line of bars (`▁▂▄▇█`), newest on the right, with the
/// current and the peak share. Samples are binned to at most `width` bars.
pub fn history_line(h: &VecDeque<f32>, width: usize) -> String {
    if h.is_empty() {
        return String::new();
    }
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let per = h.len().div_ceil(width.max(1));
    let bars: String = h
        .iter()
        .copied()
        .collect::<Vec<_>>()
        .chunks(per.max(1))
        .map(|c| {
            let v = c.iter().copied().fold(0.0f32, f32::max).clamp(0.0, 1.0);
            BARS[((v * 7.0).round() as usize).min(7)]
        })
        .collect();
    let now = h.back().copied().unwrap_or(0.0);
    let peak = h.iter().copied().fold(0.0f32, f32::max);
    format!(
        "  budget use {bars}  {:.0} % now · {:.0} % peak",
        now * 100.0,
        peak * 100.0
    )
}

/// The numbers of one emitter type, a few lines.
pub fn type_lines(t: &TypeInfo) -> String {
    let d = &t.diag;
    let mut s = format!(
        "{} ({})\n  {} dispatches · {} instance{} ({} culled) · slices {}/{}\n  {} live · {} drawn",
        d.name,
        t.module,
        d.dispatches,
        d.instances,
        if d.instances == 1 { "" } else { "s" },
        d.culled,
        d.slices_used,
        d.slices_total,
        d.alive,
        d.drawn
    );
    if let Some(g) = &t.gpu {
        s.push_str(&format!("\n  gpu {}", gpu_line(g)));
    }
    if d.saturated {
        s.push_str(&format!(
            "\n! SATURATED: {} refused, {} stolen, {} spawns without a slot,\n  {} emits dropped (budget {}): raise the budget or the capacity",
            d.refused, d.stolen, d.dropped_spawns, d.emits_dropped, d.budget
        ));
    }
    if let Some(c) = &t.counters {
        if c.collisions > 0 || c.hits_dropped > 0 || c.hits_pending > 0 || c.parent_events > 0 {
            s.push_str(&format!(
                "\n  collisions {} · hits pending {} · dropped {} · parent events {}",
                c.collisions, c.hits_pending, c.hits_dropped, c.parent_events
            ));
        }
        if c.hits_dropped > 0 {
            s.push_str(&format!(
                "\n! {} collision events did not fit the hit buffer ({}): raise `hit_capacity`",
                c.hits_dropped, t.hit_capacity
            ));
        }
    }
    if let Some(e) = &t.events {
        s.push_str(&format!(
            "\n  events: {} written · {} delivered · {} lost (ring {})",
            e.written, e.delivered, e.lost, t.ring_capacity
        ));
        if e.lost > 0 {
            s.push_str("\n! events were lost: raise `events(.., capacity = N)`");
        }
    }
    if let Some((cell, dim)) = t.grid {
        s.push_str(&format!(
            "\n  neighbours grid: cell {cell} m, {dim}^3 cells"
        ));
    }
    s
}

fn nan_text(snap: &VfxSnapshot) -> String {
    if snap.nan.types.is_empty() {
        return "NaN check: off".to_string();
    }
    if !snap.nan.any() {
        return format!(
            "NaN check: clean ({} type{})",
            snap.nan.types.len(),
            if snap.nan.types.len() == 1 { "" } else { "s" }
        );
    }
    let mut s = String::from("! NaN or Inf found:");
    for t in snap.nan.types.iter().filter(|t| t.bad_particles > 0) {
        s.push_str(&format!(
            "\n  {} ({}): {} particles",
            t.type_name, t.module, t.bad_particles
        ));
        for a in &t.attributes {
            s.push_str(&format!("\n    {}: {}", a.name, a.count));
        }
    }
    s
}

fn picked_text(snap: &VfxSnapshot, state: &VfxPanelState) -> String {
    match &snap.picked {
        Some(p) => {
            let mut s = format!(
                "{} ({})\n  slot {}, instance {}, {:.1} m from the camera, {} under the pixel{}",
                p.type_name,
                p.module,
                p.slot,
                p.instance_row,
                p.depth,
                p.candidates,
                if p.alive { "" } else { " · DEAD" }
            );
            for a in &p.attributes {
                s.push_str(&format!(
                    "\n  {:<10} {:<12} {}{}",
                    a.name,
                    a.wgsl,
                    a.text(),
                    if a.is_bad() { "  <- NaN/Inf" } else { "" }
                ));
            }
            s
        }
        None if snap.searching => "picking...".to_string(),
        None if state.pick_armed => "click a particle in the scene".to_string(),
        None if snap.misses > 0 => "no particle under that pixel".to_string(),
        None => "no particle picked".to_string(),
    }
}

// ---- building the detail pane -------------------------------------------------------------

fn build_detail(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    selected: VfxRow,
    snap: &VfxSnapshot,
    state: &VfxPanelState,
) {
    let model = &snap.model;
    let player = model.player(selected.entity);
    let head = line(commands, parent);
    let name = player.map_or_else(
        || {
            model
                .emitters
                .iter()
                .find(|e| e.entity == selected.entity)
                .map_or("?".to_string(), |e| e.name.clone())
        },
        |p| p.name.clone(),
    );
    commands.spawn((text(fonts, name, TextStyle::Header), ChildOf(head)));
    if let Some(p) = player {
        commands.spawn((
            text(fonts, p.source.clone(), TextStyle::MonoDim),
            ChildOf(head),
        ));
        build_timeline(commands, fonts, parent, p, state);
        build_parts(commands, fonts, parent, p);
        build_params(commands, fonts, parent, p);
    } else if let Some(e) = model.emitters.iter().find(|e| e.entity == selected.entity) {
        kv(commands, fonts, parent, "module", e.module);
        kv(commands, fonts, parent, "type", e.ty.clone());
    }

    // The numbers of each type of the selection.
    section(commands, fonts, parent, "emitter types");
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        ExtraText::Gpu,
        ChildOf(parent),
    ));
    let types: Vec<String> = match player {
        Some(p) => p.emitters.iter().map(|e| e.ty.clone()).collect(),
        None => model
            .emitters
            .iter()
            .filter(|e| e.entity == selected.entity)
            .map(|e| e.ty.clone())
            .collect(),
    };
    for t in types {
        commands.spawn((
            text(fonts, "", TextStyle::Mono),
            TypeText(t),
            ChildOf(parent),
        ));
    }

    // Module usage.
    section(commands, fonts, parent, "modules");
    let assets: Vec<(&str, UntypedAssetId)> = match player {
        Some(p) => p
            .emitters
            .iter()
            .filter_map(|e| e.module_asset.map(|a| (e.name.as_str(), a)))
            .collect(),
        None => model
            .emitters
            .iter()
            .filter(|e| e.entity == selected.entity)
            .map(|e| (e.name.as_str(), e.module_asset))
            .collect(),
    };
    for (emitter, asset) in assets {
        let r = line(commands, parent);
        commands.spawn((
            text(fonts, format!("`{emitter}` plays"), TextStyle::Normal),
            ChildOf(r),
        ));
        button(commands, r, "Edit module", false).observe(
            move |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
                out.write(VfxPanelCommand::EditModule(asset));
            },
        );
        for (l, who) in usage_lines(model, asset) {
            let u = line(commands, parent);
            commands.spawn((
                Node {
                    margin: UiRect::left(Val::Px(12.0)),
                    ..default()
                },
                text(fonts, l, TextStyle::MonoDim),
                ChildOf(u),
            ));
            if let Some(w) = who {
                button(commands, u, "Select", false).observe(
                    move |_: On<Activate>, mut out: MessageWriter<InspectorUiCommand>| {
                        out.write(InspectorUiCommand::SelectVfx(w));
                    },
                );
            }
        }
    }

    // Save-back.
    if player.is_some() {
        section(commands, fonts, parent, "save-back");
        let r = line(commands, parent);
        button(commands, r, "Save .vfx.ron", true).observe(
            |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
                out.write(VfxPanelCommand::Save);
            },
        );
        commands.spawn((
            text(fonts, "", TextStyle::MonoDim),
            SaveText,
            ChildOf(parent),
        ));
    }

    // Debugging.
    section(commands, fonts, parent, "debug");
    let r = line(commands, parent);
    checkbox(commands, r, "NaN check", false)
        .insert(DebugToggle::Nan)
        .observe(
            |ev: On<ValueChange<bool>>, mut out: MessageWriter<VfxPanelCommand>| {
                out.write(VfxPanelCommand::NanCheck(ev.value));
            },
        );
    checkbox(commands, r, "highlight", false)
        .insert(DebugToggle::Highlight)
        .observe(
            |ev: On<ValueChange<bool>>, mut out: MessageWriter<VfxPanelCommand>| {
                out.write(VfxPanelCommand::HighlightNan(ev.value));
            },
        );
    checkbox(commands, r, "gizmos", state.gizmos)
        .insert(DebugToggle::Gizmos)
        .observe(
            |ev: On<ValueChange<bool>>, mut out: MessageWriter<VfxPanelCommand>| {
                out.write(VfxPanelCommand::Gizmos(ev.value));
            },
        );
    checkbox(commands, r, "particles only", state.particles_only)
        .insert(DebugToggle::ParticlesOnly)
        .observe(
            |ev: On<ValueChange<bool>>, mut out: MessageWriter<VfxPanelCommand>| {
                out.write(VfxPanelCommand::ParticlesOnly(ev.value));
            },
        );
    commands.spawn((text(fonts, "", TextStyle::Mono), NanText, ChildOf(parent)));
    section(commands, fonts, parent, "colliders and fields");
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        ExtraText::World,
        ChildOf(parent),
    ));
    let r = line(commands, parent);
    button(commands, r, "Pick particle", true).observe(
        |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::ArmPicker(true));
        },
    );
    button(commands, r, "Freeze its player", false).observe(
        |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::FreezePicked);
        },
    );
    button(commands, r, "Release", false).observe(
        |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::ClearPick);
        },
    );
    commands.spawn((
        text(fonts, "", TextStyle::Mono),
        PickedText,
        ChildOf(parent),
    ));
}

fn build_timeline(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    p: &PlayerInfo,
    state: &VfxPanelState,
) {
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        StateText,
        ChildOf(parent),
    ));
    section(commands, fonts, parent, "timeline");
    let r = line(commands, parent);
    button(commands, r, "Restart", false).observe(
        |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::Restart);
        },
    );
    let paused = p.paused;
    button(commands, r, if paused { "Play" } else { "Pause" }, true)
        .insert(PlayButton)
        .observe(
            move |_: On<Activate>,
                  snap: Res<VfxSnapshot>,
                  ui: Res<InspectorUi>,
                  mut out: MessageWriter<VfxPanelCommand>| {
                let playing = selected(&ui, &snap)
                    .and_then(|r| snap.model.player(r.entity))
                    .is_some_and(|p| !p.paused);
                out.write(VfxPanelCommand::Play(!playing));
            },
        );
    button(commands, r, "Step frame", false).observe(
        |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::StepFrame);
        },
    );
    button(commands, r, "Step +0.1 s", false).observe(
        |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::Step(0.1));
        },
    );
    checkbox(commands, r, "all players of this effect", state.all_players).observe(
        |ev: On<ValueChange<bool>>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::AllPlayers(ev.value));
        },
    );
    let s = line(commands, parent);
    let max = p
        .duration
        .unwrap_or_else(|| (p.time * 1.5).max(5.0))
        .max(0.1);
    slider(commands, s, 0.0, max, p.time)
        .insert(TimeSlider)
        .observe(
            |ev: On<ValueChange<f32>>,
             mut commands: Commands,
             mut out: MessageWriter<VfxPanelCommand>| {
                commands.entity(ev.source).insert(SliderValue(ev.value));
                out.write(VfxPanelCommand::Seek(ev.value));
            },
        );
    commands.spawn((text(fonts, "", TextStyle::Mono), TimeText, ChildOf(s)));
    // The range loop.
    let l = line(commands, parent);
    checkbox(commands, l, "loop range", state.loop_on).observe(
        |ev: On<ValueChange<bool>>, mut out: MessageWriter<VfxPanelCommand>| {
            out.write(VfxPanelCommand::Loop(ev.value));
        },
    );
    number(commands, l, state.loop_from)
        .insert(LoopField(false))
        .observe(
            |ev: On<ValueChange<f32>>,
             fields: Query<(&LoopField, &NumberInputValue)>,
             mut out: MessageWriter<VfxPanelCommand>| {
                let (_, b) = loop_values(&fields);
                out.write(VfxPanelCommand::LoopBounds(ev.value, b));
            },
        );
    commands.spawn((text(fonts, "to", TextStyle::Dim), ChildOf(l)));
    number(commands, l, state.loop_to)
        .insert(LoopField(true))
        .observe(
            |ev: On<ValueChange<f32>>,
             fields: Query<(&LoopField, &NumberInputValue)>,
             mut out: MessageWriter<VfxPanelCommand>| {
                let (a, _) = loop_values(&fields);
                out.write(VfxPanelCommand::LoopBounds(a, ev.value));
            },
        );
    commands.spawn((text(fonts, "s", TextStyle::Dim), ChildOf(l)));
}

/// One of the two numbers of the range loop (`false`: the start, `true`: the end).
#[derive(Component, Clone, Copy, Debug)]
pub struct LoopField(pub bool);

/// The range as the two number inputs hold it.
fn loop_values(fields: &Query<(&LoopField, &NumberInputValue)>) -> (f32, f32) {
    let mut v = (0.0, 1.0);
    for (f, n) in fields {
        if let NumberInputValue::F32(x) = n {
            if f.0 {
                v.1 = *x;
            } else {
                v.0 = *x;
            }
        }
    }
    v
}

fn build_parts(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, p: &PlayerInfo) {
    let parts = |commands: &mut Commands, title: &str, items: Vec<(VfxPart, String)>| {
        if items.is_empty() {
            return;
        }
        section(commands, fonts, parent, title);
        for (part, label) in items {
            let r = line(commands, parent);
            commands.spawn((
                Node {
                    width: Val::Px(120.0),
                    ..default()
                },
                text(fonts, label, TextStyle::Normal),
                ChildOf(r),
            ));
            for solo in [true, false] {
                let t = PartToggle {
                    part: part.clone(),
                    solo,
                };
                checkbox(commands, r, if solo { "solo" } else { "mute" }, false)
                    .insert(t.clone())
                    .observe(
                        move |ev: On<ValueChange<bool>>,
                              mut out: MessageWriter<VfxPanelCommand>| {
                            out.write(if solo {
                                VfxPanelCommand::Solo(t.part.clone(), ev.value)
                            } else {
                                VfxPanelCommand::Mute(t.part.clone(), ev.value)
                            });
                        },
                    );
            }
            commands.spawn((
                text(fonts, "", TextStyle::MonoDim),
                PartText(part),
                ChildOf(r),
            ));
        }
    };
    parts(
        commands,
        "emitters (solo / mute)",
        p.emitters
            .iter()
            .map(|e| (VfxPart::Emitter(e.name.clone()), e.name.clone()))
            .collect(),
    );
    // Spawners: the schedule of each emitter, live.
    if p.vfx.is_some() && p.emitters.iter().any(|e| !e.spawners.is_empty()) {
        section(commands, fonts, parent, "spawners");
        for e in &p.emitters {
            for (index, sp) in e.spawners.iter().enumerate() {
                let r = line(commands, parent);
                commands.spawn((
                    Node {
                        width: Val::Px(100.0),
                        ..default()
                    },
                    text(fonts, e.name.clone(), TextStyle::Normal),
                    ChildOf(r),
                ));
                for (part, label) in spawner_parts(sp) {
                    commands.spawn((text(fonts, label, TextStyle::MonoDim), ChildOf(r)));
                    let ctl = SpawnControl {
                        emitter: e.name.clone(),
                        index,
                        part,
                    };
                    let v = spawner_value(sp, part).unwrap_or(0.0);
                    number(commands, r, v)
                        .insert(ctl.clone())
                        .observe(on_spawn_number);
                }
            }
        }
    }
    parts(
        commands,
        "tracks (solo / mute)",
        p.tracks
            .iter()
            .map(|t| {
                (
                    VfxPart::Track(t.name.clone()),
                    format!("{} {}", t.name, t.kind),
                )
            })
            .collect(),
    );
}

fn build_params(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, p: &PlayerInfo) {
    if p.params.is_empty() {
        return;
    }
    section(commands, fonts, parent, "parameters");
    for pi in &p.params {
        let r = line(commands, parent);
        commands.spawn((
            Node {
                width: Val::Px(100.0),
                ..default()
            },
            text(fonts, pi.name.clone(), TextStyle::Normal),
            ChildOf(r),
        ));
        let host = commands
            .spawn((
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    ..column(2.0)
                },
                ChildOf(r),
            ))
            .id();
        let ctl = |channel| ParamControl {
            name: pi.name.clone(),
            channel,
        };
        // The default, and the button that makes the current value the default (a `Vfx` only:
        // an `EmitterSet` has no parameters).
        if p.vfx.is_some() {
            let name = pi.name.clone();
            commands.spawn((
                text(fonts, "", TextStyle::MonoDim),
                ParamDefaultText(pi.name.clone()),
                ChildOf(r),
            ));
            button(commands, r, "Set default", false).observe(
                move |_: On<Activate>, mut out: MessageWriter<VfxPanelCommand>| {
                    out.write(VfxPanelCommand::SetParamDefault(name.clone()));
                },
            );
        }
        match pi.value {
            ParamValue::Float(v) => {
                number(commands, host, v)
                    .insert(ctl(usize::MAX))
                    .observe(on_number);
            }
            ParamValue::Color(c) => {
                let ids = spawn_color_picker(commands, fonts, host, c);
                commands
                    .entity(ids.root)
                    .insert(ctl(usize::MAX))
                    .observe(on_color);
            }
            v @ (ParamValue::Vec2(_) | ParamValue::Vec3(_) | ParamValue::Vec4(_)) => {
                let n = match v {
                    ParamValue::Vec2(_) => 2,
                    ParamValue::Vec3(_) => 3,
                    _ => 4,
                };
                let e = spawn_vec_input(commands, host, v.to_vec4(), n);
                commands.entity(e).insert(ctl(usize::MAX)).observe(on_vec);
            }
        }
    }
}

fn on_spawn_number(
    ev: On<ValueChange<f32>>,
    controls: Query<&SpawnControl>,
    mut out: MessageWriter<VfxPanelCommand>,
) {
    if let Ok(c) = controls.get(ev.source) {
        out.write(VfxPanelCommand::Gesture {
            command: Box::new(VfxPanelCommand::SetSpawner {
                emitter: c.emitter.clone(),
                index: c.index,
                part: c.part,
                value: ev.value,
            }),
            is_final: ev.is_final,
        });
    }
}

fn on_number(
    ev: On<ValueChange<f32>>,
    controls: Query<&ParamControl>,
    mut out: MessageWriter<VfxPanelCommand>,
) {
    if let Ok(c) = controls.get(ev.source) {
        out.write(VfxPanelCommand::Gesture {
            command: Box::new(VfxPanelCommand::SetParam(
                c.name.clone(),
                ParamValue::Float(ev.value),
            )),
            is_final: ev.is_final,
        });
    }
}

fn on_color(
    ev: On<ColorChange>,
    controls: Query<&ParamControl>,
    mut out: MessageWriter<VfxPanelCommand>,
) {
    if let Ok(c) = controls.get(ev.entity) {
        out.write(VfxPanelCommand::Gesture {
            command: Box::new(VfxPanelCommand::SetParam(
                c.name.clone(),
                ParamValue::Color(ev.value),
            )),
            is_final: ev.is_final,
        });
    }
}

fn on_vec(
    ev: On<VecChange>,
    controls: Query<(&ParamControl, &VecInput)>,
    mut out: MessageWriter<VfxPanelCommand>,
) {
    if let Ok((c, vi)) = controls.get(ev.entity) {
        let v = ev.value;
        let value = match vi.n {
            2 => ParamValue::Vec2(v.truncate().truncate()),
            3 => ParamValue::Vec3(v.truncate()),
            _ => ParamValue::Vec4(v),
        };
        out.write(VfxPanelCommand::Gesture {
            command: Box::new(VfxPanelCommand::SetParam(c.name.clone(), value)),
            is_final: ev.is_final,
        });
    }
}

// ---- commands ---------------------------------------------------------------------------------

/// The players a timeline, solo, mute or parameter command applies to.
fn targets(world: &World) -> Vec<Entity> {
    let snap = world.resource::<VfxSnapshot>();
    let ui = world.resource::<InspectorUi>();
    // The snapshot is refreshed once a frame, after the commands: a row whose entity was
    // despawned since still names it. Skip those rows, as `selected` skips a selection that is not
    // listed, so a command sent in the frame of a despawn reaches the next player instead of
    // nobody (the `vfx_inspector` script used to wait six frames for the snapshot to catch up).
    let alive = |r: &&VfxRow| world.get_entity(r.entity).is_ok();
    let row = ui
        .vfx
        .and_then(|e| snap.rows.iter().filter(alive).find(|r| r.entity == e))
        .or_else(|| snap.rows.iter().find(alive));
    let Some(sel) = row.and_then(|r| snap.model.player(r.entity)) else {
        return Vec::new();
    };
    if !world.resource::<VfxPanelState>().all_players || sel.vfx.is_none() {
        return vec![sel.entity];
    }
    snap.model
        .players
        .iter()
        .filter(|p| p.vfx == sel.vfx)
        .map(|p| p.entity)
        .collect()
}

pub(crate) fn apply_commands(world: &mut World) {
    let cmds: Vec<VfxPanelCommand> = world
        .resource_mut::<Messages<VfxPanelCommand>>()
        .drain()
        .collect();
    for c in cmds {
        apply_one(world, c);
    }
    loop_range(world);
}

fn apply_one(world: &mut World, c: VfxPanelCommand) {
    {
        match c {
            VfxPanelCommand::Play(play) => each_player(world, |p| {
                if play {
                    p.resume();
                } else {
                    p.pause();
                }
            }),
            VfxPanelCommand::Restart => each_player(world, VfxPlayer::restart),
            VfxPanelCommand::Seek(t) => each_player(world, |p| {
                p.pause();
                p.seek(t);
            }),
            VfxPanelCommand::Step(dt) => each_player(world, |p| {
                p.pause();
                let t = (p.time() + dt).max(0.0);
                p.seek(t);
            }),
            VfxPanelCommand::StepFrame => each_player(world, |p| {
                p.pause();
                p.seek(p.time() + FRAME_STEP);
            }),
            VfxPanelCommand::LoopBounds(from, to) => {
                let mut st = world.resource_mut::<VfxPanelState>();
                st.loop_from = from.max(0.0);
                st.loop_to = to.max(st.loop_from + FRAME_STEP);
            }
            VfxPanelCommand::Loop(on) => {
                world.resource_mut::<VfxPanelState>().loop_on = on;
                if on {
                    // Start the loop at its beginning.
                    let from = world.resource::<VfxPanelState>().loop_from;
                    each_player(world, |p| {
                        p.resume();
                        p.seek(from);
                    });
                }
            }
            VfxPanelCommand::Solo(part, on) => each_player(world, |p| {
                if on {
                    p.solo(part.clone());
                } else {
                    p.unsolo(&part);
                }
            }),
            VfxPanelCommand::Mute(part, on) => each_player(world, |p| {
                if on {
                    p.mute(part.clone());
                } else {
                    p.unmute(&part);
                }
            }),
            VfxPanelCommand::SetParam(name, value) => set_param(world, name, value, None),
            VfxPanelCommand::SetParamDefault(name) => set_param_default(world, &name),
            VfxPanelCommand::SetSpawner {
                emitter,
                index,
                part,
                value,
            } => set_spawner(world, &emitter, index, part, value, None),
            VfxPanelCommand::AllPlayers(on) => {
                world.resource_mut::<VfxPanelState>().all_players = on
            }
            VfxPanelCommand::ArmPicker(on) => world.resource_mut::<VfxPanelState>().pick_armed = on,
            VfxPanelCommand::PickAt { camera, pixel } => {
                world.resource_mut::<ParticleDebug>().pick = Some(PickRequest::at(camera, pixel));
                world.resource_mut::<VfxPanelState>().pick_armed = false;
            }
            VfxPanelCommand::ClearPick => {
                world.resource_mut::<ParticlePick>().clear();
                world.resource_mut::<VfxPanelState>().pick_armed = false;
            }
            VfxPanelCommand::FreezePicked => freeze_picked(world),
            VfxPanelCommand::NanCheck(on) => world.resource_mut::<ParticleDebug>().nan = on,
            VfxPanelCommand::HighlightNan(on) => {
                world.resource_mut::<ParticleDebug>().highlight_nan = on
            }
            VfxPanelCommand::Gizmos(on) => world.resource_mut::<VfxPanelState>().gizmos = on,
            VfxPanelCommand::ParticlesOnly(on) => {
                world.resource_mut::<VfxPanelState>().particles_only = on
            }
            VfxPanelCommand::Save => save_selected(world),
            VfxPanelCommand::EditModule(asset) => {
                world.write_message(InspectorUiCommand::SelectParticle(asset));
                world.write_message(InspectorUiCommand::Show(Panel::Particles));
            }
            VfxPanelCommand::Gesture { command, is_final } => match *command {
                VfxPanelCommand::SetParam(name, value) => {
                    set_param(world, name, value, Some(is_final));
                }
                VfxPanelCommand::SetSpawner {
                    emitter,
                    index,
                    part,
                    value,
                } => set_spawner(world, &emitter, index, part, value, Some(is_final)),
                other => apply_one(world, other),
            },
        }
    }
}

/// The range loop: a player that is playing and has reached the end of the range goes back to its
/// start (a seek into the past: it replays hidden, so a range that starts late costs a few
/// frames).
fn loop_range(world: &mut World) {
    let st = world.resource::<VfxPanelState>();
    if !st.loop_on {
        return;
    }
    let (from, to) = (st.loop_from, st.loop_to);
    each_player(world, |p| {
        if !p.is_paused() && p.state() == prism_vfx::VfxState::Playing && p.time() >= to {
            p.seek(from);
        }
    });
}

/// The `Vfx` the selected player plays, and the player.
fn selected_vfx(world: &World) -> Option<(AssetId<Vfx>, Entity)> {
    selected_vfx_of(
        world.resource::<InspectorUi>(),
        world.resource::<VfxSnapshot>(),
    )
}

/// The effect asset of the selected player (the undo scope of the VFX page).
pub(crate) fn selected_vfx_of(
    ui: &InspectorUi,
    snap: &VfxSnapshot,
) -> Option<(AssetId<Vfx>, Entity)> {
    let p = selected(ui, snap).and_then(|r| snap.model.player(r.entity))?;
    Some((p.vfx?, p.entity))
}

fn set_param_default(world: &mut World, name: &str) {
    let Some((id, player)) = selected_vfx(world) else {
        set_status(
            world,
            "select a player of an effect to change its defaults".into(),
        );
        return;
    };
    let Some(value) = world
        .get::<VfxPlayer>(player)
        .and_then(|p| p.named_param(name))
    else {
        return;
    };
    let ok = world
        .resource_mut::<Assets<Vfx>>()
        .get_mut(id)
        .is_some_and(|mut v| v.set_param_default(name, value));
    world.resource_mut::<VfxPanelState>().unsaved_stale = true;
    set_status(
        world,
        if ok {
            format!("the default of `{name}` is now its current value (Save writes it to the file)")
        } else {
            format!("`{name}` has no default of that type")
        },
    );
}

fn set_spawner(
    world: &mut World,
    emitter: &str,
    index: usize,
    part: SpawnPart,
    value: f32,
    gesture: Option<bool>,
) {
    let Some((id, _)) = selected_vfx(world) else {
        return;
    };
    let mut vfxs = world.resource_mut::<Assets<Vfx>>();
    let Some(v) = vfxs.get(id) else { return };
    let Some(old_spawns) = v
        .emitters()
        .find(|(n, _)| *n == emitter)
        .map(|(_, e)| e.emitter().spawners().to_vec())
    else {
        return;
    };
    let mut spawns = old_spawns.clone();
    let Some(new) = spawns
        .get(index)
        .and_then(|s| with_spawner_value(s, part, value))
    else {
        return;
    };
    if spawns[index] == new {
        // No change: do not mark the asset modified.
        if gesture == Some(true)
            && let Some(mut s) = world.get_resource_mut::<UndoStack>()
        {
            s.end_gesture(&UndoScope::Effect(id.untyped()));
        }
        return;
    }
    spawns[index] = new;
    let new_spawns = spawns.clone();
    if let Some(mut v) = vfxs.get_mut(id) {
        v.set_spawners(emitter, spawns);
    }
    world.resource_mut::<VfxPanelState>().unsaved_stale = true;
    let scope = UndoScope::Effect(id.untyped());
    let key = format!("{id:?}/{emitter}/{index}/{part:?}");
    let label = format!("Set {emitter}.{}", spawn_part_name(part, index));
    let (e1, e2) = (emitter.to_string(), emitter.to_string());
    let undo: UndoOp = Arc::new(move |w| {
        if let Some(mut v) = w.resource_mut::<Assets<Vfx>>().get_mut(id) {
            v.set_spawners(&e1, old_spawns.clone());
        }
        if let Some(mut s) = w.get_resource_mut::<VfxPanelState>() {
            s.unsaved_stale = true;
        }
    });
    let redo: UndoOp = Arc::new(move |w| {
        if let Some(mut v) = w.resource_mut::<Assets<Vfx>>().get_mut(id) {
            v.set_spawners(&e2, new_spawns.clone());
        }
        if let Some(mut s) = w.get_resource_mut::<VfxPanelState>() {
            s.unsaved_stale = true;
        }
    });
    if let Some(mut stack) = world.get_resource_mut::<UndoStack>() {
        stack.record_gesture(
            scope,
            gesture.map(|_| key),
            label,
            undo,
            redo,
            gesture.unwrap_or(true),
        );
    }
}

/// How a spawner number is named in an undo label.
fn spawn_part_name(part: SpawnPart, index: usize) -> String {
    match part {
        SpawnPart::Value => format!("spawner {}", index + 1),
        SpawnPart::BurstTime(n) => format!("burst {} time", n + 1),
        SpawnPart::BurstCount(n) => format!("burst {} count", n + 1),
    }
}

/// Sets a named parameter on the players the commands reach, and records the undo step
/// (`Set param tint`): the old value of every player that had its own is restored.
fn set_param(world: &mut World, name: String, value: ParamValue, gesture: Option<bool>) {
    let players = targets(world);
    let olds: Vec<(Entity, Option<ParamValue>)> = players
        .iter()
        .map(|e| {
            (
                *e,
                world
                    .get::<VfxPlayer>(*e)
                    .and_then(|p| p.named_param(&name)),
            )
        })
        .collect();
    each_player(world, |p| p.set_named_param(name.clone(), value));
    if olds.iter().all(|(_, o)| *o == Some(value)) {
        return;
    }
    let Some((id, _)) = selected_vfx(world) else {
        return;
    };
    let scope = UndoScope::Effect(id.untyped());
    let key = format!("{id:?}/param/{name}");
    let ents: Vec<Entity> = players;
    let (n1, n2) = (name.clone(), name.clone());
    let undo: UndoOp = Arc::new(move |w| {
        for (e, old) in &olds {
            if let (Some(mut p), Some(old)) = (w.get_mut::<VfxPlayer>(*e), old) {
                p.set_named_param(n1.clone(), *old);
            }
        }
    });
    let redo: UndoOp = Arc::new(move |w| {
        for e in &ents {
            if let Some(mut p) = w.get_mut::<VfxPlayer>(*e) {
                p.set_named_param(n2.clone(), value);
            }
        }
    });
    if let Some(mut stack) = world.get_resource_mut::<UndoStack>() {
        stack.record_gesture(
            scope,
            gesture.map(|_| key),
            format!("Set param {name}"),
            undo,
            redo,
            gesture.unwrap_or(true),
        );
    }
}

fn each_player(world: &mut World, mut f: impl FnMut(&mut VfxPlayer)) {
    for e in targets(world) {
        if let Some(mut p) = world.get_mut::<VfxPlayer>(e) {
            f(&mut p);
        }
    }
}

/// Records what a command did (the tests read [`VfxPanelState::status`]) and says it in a toast:
/// the panel no longer keeps the line on screen (session U5).
fn set_status(world: &mut World, status: String) {
    crate::shell::notify::status_toast(world, "VFX", &status);
    world.resource_mut::<VfxPanelState>().status = status;
}

fn freeze_picked(world: &mut World) {
    let Some(picked) = world.resource::<VfxSnapshot>().picked.clone() else {
        set_status(world, "nothing is picked".into());
        return;
    };
    let owner = world
        .resource::<VfxSnapshot>()
        .model
        .players
        .iter()
        .find(|p| {
            p.emitters
                .iter()
                .any(|e| e.ty == picked.type_name && e.row == Some(picked.instance_row))
        })
        .map(|p| p.entity);
    match owner {
        Some(e) => {
            if let Some(mut p) = world.get_mut::<VfxPlayer>(e) {
                p.pause();
            }
            world.write_message(InspectorUiCommand::SelectVfx(e));
            set_status(world, "the picked particle's player is paused".into());
        }
        None => {
            set_status(
                world,
                "the picked particle belongs to an entity emitter (no player to pause)".into(),
            );
        }
    }
}

fn save_selected(world: &mut World) {
    let vfx = {
        let snap = world.resource::<VfxSnapshot>();
        let ui = world.resource::<InspectorUi>();
        selected(ui, snap)
            .and_then(|r| snap.model.player(r.entity))
            .and_then(|p| p.vfx)
    };
    let status = match vfx {
        None => "select a player of an effect to save".to_string(),
        Some(id) => match prism_vfx::save::save_vfx(world, id) {
            Ok(r) if r.written.is_empty() => format!("{}: nothing to save", r.path),
            Ok(r) => format!("saved {}: {}", r.path, r.written.join(", ")),
            Err(e) => format!("save failed: {e}"),
        },
    };
    info!("VFX panel: {status}");
    world.resource_mut::<VfxPanelState>().unsaved_stale = true;
    set_status(world, status);
}

/// Left click on the scene while the picker is armed: picks the particle under the cursor.
fn click_to_pick(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    hover: Option<Res<HoverMap>>,
    nodes: Query<(), With<ComputedNode>>,
    cameras: Query<(Entity, &Camera, &RenderTarget), With<Camera3d>>,
    state: Res<VfxPanelState>,
    mut out: MessageWriter<VfxPanelCommand>,
) {
    if !state.pick_armed || !mouse.is_some_and(|m| m.just_pressed(MouseButton::Left)) {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    if let Some(h) = hover
        && h.get(&PointerId::Mouse)
            .is_some_and(|m| m.keys().any(|e| nodes.contains(*e)))
    {
        return;
    }
    let mut cams: Vec<_> = cameras.iter().filter(|(_, c, _)| c.is_active).collect();
    cams.sort_by_key(|(_, c, _)| c.order);
    for (e, cam, _) in cams {
        let Some(size) = cam.physical_target_size() else {
            continue;
        };
        let vp = cam.physical_viewport_rect();
        if let Some(pos) = cursor_to_pixel(window.size(), size, vp, cursor) {
            let origin = vp.map_or(UVec2::ZERO, |r| r.min);
            out.write(VfxPanelCommand::PickAt {
                camera: e,
                pixel: (pos - origin).as_vec2() + Vec2::splat(0.5),
            });
            return;
        }
    }
}

/// Frames of position a moving collider's trail keeps.
const TRAIL_FRAMES: usize = 45;
/// The most tick marks a collider's tag draws (`tag 9` draws six).
const MAX_TAG_TICKS: u32 = 6;

/// Colliders, force fields and the picked particle, as gizmos: colored by **layer**, a tick
/// above a collider for each unit of its **tag** (up to six), an arrow and a trail for one that
/// **moves** (its measured velocity, the one the collision pass reads), and a white flash of all
/// the colliders for a few frames when the types count a new collision.
fn draw_gizmos(
    mut gizmos: Gizmos,
    state: Res<VfxPanelState>,
    snap: Res<VfxSnapshot>,
    colliders: Query<(Entity, &ParticleCollider, &GlobalTransform)>,
    fields: Query<(&prism_particles::ForceField, &GlobalTransform)>,
    mut trails: Local<HashMap<Entity, VecDeque<Vec3>>>,
) {
    use prism_particles::ColliderShape as S;
    if let Some(p) = &snap.picked
        && let Some(pos) = p.floats("pos")
        && pos.iter().all(|c| c.is_finite())
    {
        let c = Vec3::new(pos[0], pos[1], pos[2]);
        gizmos.sphere(
            Isometry3d::from_translation(c),
            0.12,
            default_color(&token::VIZ_MARKER),
        );
    }
    if !state.gizmos {
        trails.clear();
        return;
    }
    let velocity_of = |e: Entity| {
        snap.world
            .iter()
            .find(|o| o.entity == e)
            .map_or(Vec3::ZERO, |o| o.velocity)
    };
    let flash = snap.hit_flash > 0;
    for (e, c, gt) in &colliders {
        let color = if flash {
            Color::WHITE
        } else {
            layer_color(c.layers, false)
        };
        let (scale, rotation, translation) = gt.to_scale_rotation_translation();
        let iso = Isometry3d::new(translation, rotation);
        match c.shape {
            S::Sphere { radius } => {
                gizmos.sphere(iso, radius * scale.max_element(), color);
            }
            S::Cuboid { half_extents } => {
                gizmos.cube(
                    Transform {
                        translation,
                        rotation,
                        scale: half_extents * 2.0 * scale,
                    },
                    color,
                );
            }
            S::Capsule {
                radius,
                half_length,
            } => {
                gizmos.primitive_3d(
                    &Capsule3d::new(radius * scale.max_element(), half_length * 2.0 * scale.y),
                    iso,
                    color,
                );
            }
            S::Plane => {
                gizmos.grid(
                    Isometry3d::new(
                        translation,
                        rotation * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    ),
                    UVec2::splat(20),
                    Vec2::splat(1.0),
                    color,
                );
            }
        }
        // The tag: a small ring above the shape's origin per unit.
        for i in 0..c.tag.min(MAX_TAG_TICKS) {
            gizmos.circle(
                Isometry3d::new(
                    translation + Vec3::Y * (0.18 + 0.1 * i as f32),
                    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                ),
                0.06,
                color,
            );
        }
        // A container is marked with an inward arrow.
        if c.inverted {
            gizmos.arrow(translation + Vec3::Y * 0.6, translation, color);
        }
        // Motion: an arrow of where it goes in a third of a second, and its recent path.
        let v = velocity_of(e);
        let trail = trails.entry(e).or_default();
        if v.length() > 0.01 {
            gizmos.arrow(
                translation,
                translation + v * 0.33,
                default_color(&token::VIZ_VELOCITY),
            );
            if trail.back() != Some(&translation) {
                trail.push_back(translation);
            }
        } else if !trail.is_empty() {
            trail.pop_front();
        }
        while trail.len() > TRAIL_FRAMES {
            trail.pop_front();
        }
        if trail.len() > 1 {
            gizmos.linestrip(trail.iter().copied(), color.with_alpha(0.6));
        }
    }
    trails.retain(|e, _| colliders.contains(*e));
    for (f, gt) in &fields {
        let (_, rotation, translation) = gt.to_scale_rotation_translation();
        let field_color = layer_color(f.layers, true);
        if let Some(r) = f.radius {
            gizmos.sphere(Isometry3d::from_translation(translation), r, field_color);
        }
        let dir = rotation * f.direction.normalize_or_zero();
        if dir != Vec3::ZERO {
            gizmos.arrow(translation, translation + dir * 1.5, field_color);
        }
    }
}

/// What a mesh was before the "particles only" view hid it.
#[derive(Component, Clone, Copy, Debug)]
struct HiddenByParticlesOnly(Visibility);

/// The "particles only" view: hides every `Mesh3d` that is not a particle draw (entities on their
/// own render layers, like the material preview, are left alone) and puts them back when the view
/// is switched off. Meshes spawned while it is on are hidden too.
fn particles_only_view(
    state: Res<VfxPanelState>,
    mut commands: Commands,
    meshes: Query<
        (Entity, &Visibility),
        (
            With<Mesh3d>,
            Without<prism_particles::ParticleDraw>,
            Without<bevy::camera::visibility::RenderLayers>,
            Without<HiddenByParticlesOnly>,
        ),
    >,
    hidden: Query<(Entity, &HiddenByParticlesOnly)>,
) {
    if state.particles_only {
        for (e, v) in &meshes {
            if *v != Visibility::Hidden {
                commands
                    .entity(e)
                    .insert((HiddenByParticlesOnly(*v), Visibility::Hidden));
            }
        }
    } else {
        for (e, h) in &hidden {
            commands
                .entity(e)
                .insert(h.0)
                .remove::<HiddenByParticlesOnly>();
        }
    }
}

pub(crate) fn build(app: &mut App) {
    app.add_systems(Update, particles_only_view);
    app.init_resource::<VfxPanelState>()
        .init_resource::<VfxSnapshot>()
        .add_message::<VfxPanelCommand>()
        .add_systems(Update, click_to_pick);
    if app.world().contains_resource::<Assets<Mesh>>() {
        // Gizmos need Bevy's gizmo plugin (part of `DefaultPlugins`).
        app.add_systems(
            Update,
            draw_gizmos.run_if(resource_exists::<GizmoConfigStore>),
        );
    }
}

/// The run condition of the systems that read the effects: the VFX plugin is there.
pub(crate) fn vfx_present(
    types: Option<Res<prism_particles::ParticleTypes>>,
    set: Option<Res<prism_vfx::VfxSetParams>>,
) -> bool {
    types.is_some() && set.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(entity: Entity) -> PlayerInfo {
        PlayerInfo {
            entity,
            name: "p".into(),
            vfx: None,
            source: "(code) EmitterSet".into(),
            state: prism_vfx::VfxState::Playing,
            time: 0.0,
            duration: None,
            paused: false,
            looping: false,
            time_scale: 1.0,
            lod_culled: false,
            emitters: Vec::new(),
            tracks: Vec::new(),
            params: Vec::new(),
        }
    }

    /// The snapshot is refreshed once a frame, in no fixed order with the commands: a command can
    /// see a row whose entity was despawned in the meantime. It must go to the next live player,
    /// not to the dead one (prism-3xc.18: the `vfx_inspector` script used to wait six frames).
    #[test]
    fn commands_skip_a_row_whose_entity_was_despawned() {
        let mut world = World::new();
        world.init_resource::<VfxPanelState>();
        world.init_resource::<InspectorUi>();
        let dead = world.spawn_empty().id();
        let live = world.spawn_empty().id();
        let mut snap = VfxSnapshot::default();
        snap.model.players = vec![player(dead), player(live)];
        snap.rows = vec![
            VfxRow {
                entity: dead,
                player: true,
            },
            VfxRow {
                entity: live,
                player: true,
            },
        ];
        world.insert_resource(snap);
        world.resource_mut::<InspectorUi>().vfx = Some(dead);
        assert_eq!(targets(&world), [dead], "alive: the selection wins");
        world.despawn(dead);
        assert_eq!(
            targets(&world),
            [live],
            "the despawned selection falls through to the live player"
        );
    }
}
