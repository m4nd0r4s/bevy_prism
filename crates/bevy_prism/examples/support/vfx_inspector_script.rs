//! Inspector script of the `vfx_inspector` example: with `--features inspector` and
//! `PRISM_INSPECTOR_CHECK=1` (`PRISM_EXIT_AFTER=1500`) it drives the VFX panel through the controls'
//! own messages and checks **by pixels and counters**:
//!
//! 1. the panel lists the players and the entity emitter and builds the timeline, the toggles;
//! 2. **scrub**: a seek moves every player of the effect to that moment, paused; the cool embers
//!    show more at 2 s than at 0.3 s;
//! 3. **mute and solo**: muting the cool emitter removes its pixels, soloing it removes the warm ones;
//! 4. **parameter**: the `tint` parameter turns the light on the ground green;
//! 5. **save-back to a temporary copy**: a module edit (the real slider event) shows the unsaved
//!    marker, **Save** writes the child file only (minimal diff, comments and `inherits:` kept, the
//!    base untouched), a reload of it is recognized as our own and does not undo a later edit;
//! 6. **picker**: a click on the brightest pixel of the frozen scene finds a glint near it, with
//!    its attributes by name, and "freeze" pauses its player;
//! 7. **diagnostics**: one entry per emitter type with its dispatches and slices;
//! 8. **NaN check**: a row with NaN and Inf injected on purpose is named by type and attribute with
//!    the exact counts; the highlight paints the bad particles magenta;
//! 9. **overdraw**: the view turns the dense core of a column far brighter than a single layer;
//! 10. **spawners and defaults** (prism-9g0.33.9): a spawner's rate and a parameter's default are
//!     edited through the panel's messages, the effect changes live, the unsaved marker names them
//!     and **Save** writes them into the temporary copy (the base untouched);
//! 11. **timeline** (prism-9g0.33.11): "step frame" moves every player of the effect by exactly one
//!     frame, and a looped range keeps the clock inside it;
//! 12. **world and GPU** (prism-9g0.33.12, .14, .15): the colliders and the field are listed with
//!     their layers and tags, a collider the script moves has its measured velocity, the panel
//!     shows GPU time per stage, and the **particles-only** view takes the ground out of the render.
//!
//! The scene runs on the fixed 1/60 s step, so every wait is a number of frames. The temporary
//! files (`assets/vfx/inspector_check*.vfx.ron`) are removed at the end.
//! `PRISM_INSPECTOR_SHOTS=<folder>` saves a PNG of the presentation image (scene and panel) at the
//! marked steps.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui_widgets::{Activate, ValueChange};
use bevy::window::PrimaryWindow;
use bevy_prism::debug::DebugView;
use bevy_prism::example::{ExampleCaptureCamera, ExampleCaptures, world_to_capture};
use bevy_prism::inspector::panels::particles::{ParticleDirty, ParticleField, ParticleSaveButton};
use bevy_prism::inspector::panels::vfx::{
    FRAME_STEP, PartToggle, SpawnControl, TimeSlider, VfxPanelCommand, VfxPanelState, VfxSnapshot,
    world_line,
};
use bevy_prism::inspector::{
    DetailsCommand, InspectorUi, InspectorUiCommand, Panel, ViewCommand, ViewSelection,
};
use bevy_prism::particles::debug::ParticleNanReport;
use bevy_prism::particles::{ParticleCollider, ParticleLayers};
use bevy_prism::vfx::save::VfxSaves;
use bevy_prism::vfx::tools::{GpuTimingState, SpawnPart, spawner_value};
use bevy_prism::vfx::{ParamValue, VfxPart, VfxPlayer};

use super::{CurveSparks, LEFT};

/// Frames the pipelines need before the script starts.
const START: u32 = 240;

const BASE_FILE: &str = "vfx/inspector_check_base.vfx.ron";
const CHILD_FILE: &str = "vfx/inspector_check.vfx.ron";

/// The script's result.
#[derive(Resource, Default, Debug)]
pub struct InspectorScript {
    pub enabled: bool,
    pub notes: Vec<String>,
    pub failures: Vec<String>,
    pub done: bool,
    frame: u32,
    phase: Phase,
    mark: u32,
    base: Option<Counts>,
    cool_early: u32,
    alive_early: u32,
    ground_before: f32,
    param_set: bool,
    base_text: String,
    child_text: String,
    check: Option<Entity>,
    handle: Option<Handle<bevy_prism::vfx::Vfx>>,
    target: Vec2,
    /// The timeline phase: the clock the step started from, and what the range loop did.
    step_from: f32,
    loop_max: f32,
    loop_wraps: u32,
    loop_last: f32,
    mover: Option<Entity>,
    ground_full: Option<LinearRgba>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Open,
    Populated,
    SeekEarly,
    SeekLate,
    MuteBase,
    MuteEmbers,
    SoloEmbers,
    Param,
    SaveSetup,
    SaveEdit,
    SaveClick,
    SaveReload,
    Spawners,
    PickFind,
    PickWait,
    Diag,
    Nan,
    NanHighlight,
    Overdraw,
    Timeline,
    World,
    Finish,
    Done,
}

/// Pixel counts of a capture: cool (embers), warm (glints and the lit ground), magenta.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    cool: u32,
    warm: u32,
    magenta: u32,
    max_luma: f32,
    brightest: Vec2,
}

impl InspectorScript {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var("PRISM_INSPECTOR_CHECK").is_ok_and(|v| v == "1"),
            ..default()
        }
    }

    fn ok(&mut self, cond: bool, what: impl Into<String>) {
        let w = what.into();
        info!("script {}: {w}", if cond { "ok" } else { "FAIL" });
        if cond {
            self.notes.push(w);
        } else {
            self.failures.push(w);
        }
    }

    /// `(passed, text)` for the `ExampleCheck`.
    pub fn verdict(&self) -> (bool, String) {
        if !self.done {
            return (false, "inspector script did not finish".into());
        }
        let ok = self.failures.is_empty();
        let mut s = format!("inspector: {}", self.notes.join("; "));
        if !ok {
            s.push_str(&format!(" | FAILURES: {}", self.failures.join("; ")));
        }
        (ok, s)
    }

    fn go(&mut self, phase: Phase) {
        self.phase = phase;
        self.mark = self.frame;
    }
}

fn assets_dir() -> std::path::PathBuf {
    let base = std::env::var_os("BEVY_ASSET_ROOT")
        .or_else(|| std::env::var_os("CARGO_MANIFEST_DIR"))
        .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from);
    base.join("assets")
}

fn cleanup() {
    for f in [BASE_FILE, CHILD_FILE] {
        let _ = std::fs::remove_file(assets_dir().join(f));
    }
}

fn shot(world: &mut World, name: &str) {
    let (Ok(dir), Some(present)) = (
        std::env::var("PRISM_INSPECTOR_SHOTS"),
        world.resource::<ExampleCaptures>().presentation().cloned(),
    ) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    world.commands().spawn(Screenshot::image(present)).observe(save_to_disk(path));
}

fn capture(world: &mut World, name: &str) {
    world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
        let mut cmd = w.commands();
        caps.request(&mut cmd, name);
    });
}

fn scroll_to(world: &mut World, panel: Panel, y: f32) {
    let area = world.resource::<InspectorUi>().scroll_area(panel);
    if let Some(mut p) = area.and_then(|a| world.get_mut::<ScrollPosition>(a)) {
        p.y = y;
    }
}

fn counts(world: &World, name: &str) -> Option<Counts> {
    let img = world.resource::<ExampleCaptures>().get(name)?;
    let mut c = Counts::default();
    for y in (0..img.height()).step_by(2) {
        for x in (0..img.width()).step_by(2) {
            let Ok(col) = img.get_color_at(x, y) else {
                continue;
            };
            let l = col.to_linear();
            let (r, g, b) = (l.red, l.green, l.blue);
            if b > 0.15 && b > r * 1.3 {
                c.cool += 1;
            }
            if r > 0.2 && r > b * 1.5 {
                c.warm += 1;
            }
            if r > 0.6 && b > 0.6 && g < 0.35 {
                c.magenta += 1;
            }
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if luma > c.max_luma {
                c.max_luma = luma;
                c.brightest = Vec2::new(x as f32, y as f32);
            }
        }
    }
    Some(c)
}

/// Mean color of the capture around a world point.
fn ground(world: &mut World, name: &str, at: Vec3) -> Option<LinearRgba> {
    let mut cams =
        world.query_filtered::<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>();
    let mut windows = world.query_filtered::<&Window, With<PrimaryWindow>>();
    let (cam, gt) = cams.single(world).ok()?;
    let window = windows.single(world).ok()?;
    let img = world.resource::<ExampleCaptures>().get(name)?;
    let p = world_to_capture((cam, gt), window, img, at)?;
    Some(bevy_prism::example::mean_color(img, p, 30.0))
}

fn capture_camera(world: &mut World) -> Option<Entity> {
    let mut q = world.query_filtered::<Entity, With<ExampleCaptureCamera>>();
    q.iter(world).next()
}

/// Live embers of the left demo player (the latest readback).
fn embers_alive(world: &World) -> u32 {
    world
        .resource::<VfxSnapshot>()
        .model
        .players
        .iter()
        .find(|p| p.name == "demo-left")
        .and_then(|p| p.emitters.iter().find(|e| e.name == "embers"))
        .and_then(|e| e.alive)
        .unwrap_or(0)
}

fn player_times(world: &mut World) -> Vec<(f32, bool)> {
    let mut q = world.query::<(&VfxPlayer, &Name)>();
    q.iter(world)
        .filter(|(_, n)| n.as_str().starts_with("demo-"))
        .map(|(p, _)| (p.time(), p.is_paused()))
        .collect()
}

fn cmd(world: &mut World, c: VfxPanelCommand) {
    world.write_message(c);
}

fn module_swirl(world: &World, id: bevy::asset::UntypedAssetId) -> Option<f32> {
    let id = id.try_typed::<CurveSparks>().ok()?;
    world.resource::<Assets<CurveSparks>>().get(id).map(|m| m.swirl)
}

fn set_swirl(world: &mut World, value: f32) -> bool {
    let mut q = world.query::<(Entity, &ParticleField)>();
    let Some(e) = q.iter(world).find(|(_, f)| f.name == "swirl").map(|(e, ..)| e) else {
        // A closed category does not spawn its rows: ask for them, the caller tries again.
        world.write_message(InspectorUiCommand::Details(DetailsCommand::ExpandAll));
        return false;
    };
    world.trigger(ValueChange { source: e, value, is_final: true });
    true
}

/// The script (exclusive system, `Update`, after `verify`).
pub fn run(world: &mut World) {
    if !world.resource::<InspectorScript>().enabled || world.resource::<InspectorScript>().done {
        return;
    }
    world.resource_mut::<InspectorScript>().frame += 1;
    let frame = world.resource::<InspectorScript>().frame;
    if frame < START {
        return;
    }
    let (phase, since) = {
        let s = world.resource::<InspectorScript>();
        (s.phase, frame - s.mark.max(START - 1) - 1)
    };
    let mut s = world.remove_resource::<InspectorScript>().unwrap();
    step(world, &mut s, phase, since);
    world.insert_resource(s);
}

fn step(world: &mut World, s: &mut InspectorScript, phase: Phase, since: u32) {
    match phase {
        Phase::Open => {
            if since == 0 {
                world.write_message(InspectorUiCommand::Show(Panel::Vfx));
            } else if since >= 12 {
                s.go(Phase::Populated);
            }
        }
        Phase::Populated if since < 6 => {}
        Phase::Populated => {
            let (rows, players, emitters) = {
                let snap = world.resource::<VfxSnapshot>();
                (snap.rows.len(), snap.model.players.len(), snap.model.emitters.len())
            };
            s.ok(
                players == 2 && emitters == 1 && rows == 3,
                format!("VFX panel: {players} players and {emitters} entity emitter listed"),
            );
            let sliders = world.query::<&TimeSlider>().iter(world).count();
            let toggles = world.query::<&PartToggle>().iter(world).count();
            s.ok(
                sliders == 1 && toggles == 6,
                format!("timeline: {sliders} slider, {toggles} solo/mute toggles (2 emitters and 1 track)"),
            );
            shot(world, "vfx_panel");
            s.go(Phase::SeekEarly);
        }
        Phase::SeekEarly => match since {
            // Forward first, so the next seek is certainly into the past (a looping clock may
            // just happen to be at the target), and the effect restarts from the beginning.
            0 => cmd(world, VfxPanelCommand::Seek(3.5)),
            60 => cmd(world, VfxPanelCommand::Seek(0.3)),
            76 => {
                let t = player_times(world);
                s.ok(
                    t.len() == 2 && t.iter().all(|(t, paused)| (t - 0.3).abs() < 0.11 && *paused),
                    format!("scrub: both players of the effect at 0.3 s, paused ({t:?})"),
                );
                s.alive_early = embers_alive(world);
                capture(world, "t03");
            }
            n if n > 76 => {
                if let Some(c) = counts(world, "t03") {
                    s.cool_early = c.cool;
                    s.go(Phase::SeekLate);
                } else if n > 300 {
                    s.failures.push("no capture at 0.3 s".into());
                    s.go(Phase::SeekLate);
                }
            }
            _ => {}
        },
        Phase::SeekLate => match since {
            0 => cmd(world, VfxPanelCommand::Seek(2.0)),
            30 => {
                let t = player_times(world);
                s.ok(
                    t.iter().all(|(t, paused)| (t - 2.0).abs() < 0.11 && *paused),
                    format!("scrub: both at 2.0 s ({t:?})"),
                );
                capture(world, "t20");
            }
            n if n > 30 => {
                if let Some(c) = counts(world, "t20") {
                    let late = embers_alive(world);
                    s.ok(
                        c.cool > 100 && late > s.alive_early * 2 && s.alive_early > 0,
                        format!(
                            "scrub: {late} embers alive at 2.0 s against {} at 0.3 s (the column has grown; {} cool px)",
                            s.alive_early, c.cool
                        ),
                    );
                    cmd(world, VfxPanelCommand::Play(true));
                    s.go(Phase::MuteBase);
                } else if n > 300 {
                    s.failures.push("no capture at 2.0 s".into());
                    s.go(Phase::MuteBase);
                }
            }
            _ => {}
        },
        Phase::MuteBase => {
            if since == 80 {
                capture(world, "base");
            } else if since > 80
                && let Some(c) = counts(world, "base")
            {
                s.ok(
                    c.cool > 100 && c.warm > 1000,
                    format!("playing: {} cool px, {} warm px", c.cool, c.warm),
                );
                s.base = Some(c);
                cmd(world, VfxPanelCommand::Mute(VfxPart::emitter("embers"), true));
                s.go(Phase::MuteEmbers);
            }
        }
        Phase::MuteEmbers => {
            if since == 8 {
                capture(world, "muted");
            } else if since > 8
                && let Some(c) = counts(world, "muted")
            {
                let base = s.base.unwrap_or_default();
                s.ok(
                    c.cool * 3 < base.cool && c.warm * 2 > base.warm,
                    format!(
                        "mute `embers`: cool px {} -> {}, warm px {} -> {}",
                        base.cool, c.cool, base.warm, c.warm
                    ),
                );
                cmd(world, VfxPanelCommand::Mute(VfxPart::emitter("embers"), false));
                cmd(world, VfxPanelCommand::Solo(VfxPart::emitter("embers"), true));
                s.go(Phase::SoloEmbers);
            }
        }
        Phase::SoloEmbers => {
            if since == 8 {
                capture(world, "solo");
                shot(world, "vfx_solo");
            } else if since > 8
                && let Some(c) = counts(world, "solo")
            {
                let base = s.base.unwrap_or_default();
                s.ok(
                    c.warm * 5 < base.warm && c.cool * 2 > base.cool,
                    format!(
                        "solo `embers`: warm px {} -> {}, cool px {} -> {}",
                        base.warm, c.warm, base.cool, c.cool
                    ),
                );
                cmd(world, VfxPanelCommand::Solo(VfxPart::emitter("embers"), false));
                s.go(Phase::Param);
            }
        }
        Phase::Param => {
            let patch = LEFT + Vec3::new(0.0, 0.0, 2.5);
            if !s.param_set {
                if since == 10 {
                    capture(world, "p0");
                } else if since > 10
                    && let Some(g) = ground(world, "p0", patch)
                {
                    s.ground_before = g.green / g.red.max(1e-4);
                    cmd(
                        world,
                        VfxPanelCommand::SetParam(
                            "tint".into(),
                            ParamValue::Color(LinearRgba::new(0.1, 1.0, 0.1, 1.0)),
                        ),
                    );
                    s.param_set = true;
                    s.mark = s.frame;
                }
            } else if since == 10 {
                capture(world, "p1");
            } else if since > 10
                && let Some(g) = ground(world, "p1", patch)
            {
                let after = g.green / g.red.max(1e-4);
                s.ok(
                    after > s.ground_before * 1.8,
                    format!(
                        "parameter `tint`: the ground's green/red {:.2} -> {after:.2}",
                        s.ground_before
                    ),
                );
                cmd(
                    world,
                    VfxPanelCommand::SetParam(
                        "tint".into(),
                        ParamValue::Color(LinearRgba::new(1.0, 0.42, 0.08, 1.0)),
                    ),
                );
                s.go(Phase::SaveSetup);
            }
        }
        Phase::SaveSetup => match since {
            0 => {
                // Private copies of the files: the committed assets are never written.
                let dir = assets_dir().join("vfx");
                s.base_text =
                    std::fs::read_to_string(dir.join("inspector_demo.vfx.ron")).unwrap_or_default();
                s.child_text = std::fs::read_to_string(dir.join("inspector_demo_warm.vfx.ron"))
                    .unwrap_or_default()
                    .replace("vfx/inspector_demo.vfx.ron", BASE_FILE);
                let _ = std::fs::write(assets_dir().join(BASE_FILE), &s.base_text);
                let _ = std::fs::write(assets_dir().join(CHILD_FILE), &s.child_text);
                s.handle = Some(world.resource::<AssetServer>().load(CHILD_FILE));
            }
            n if n > 0 => {
                let ready = s
                    .handle
                    .as_ref()
                    .is_some_and(|h| world.resource::<Assets<bevy_prism::vfx::Vfx>>().contains(h));
                if ready && s.check.is_none() {
                    let h = s.handle.clone().unwrap();
                    s.check = Some(
                        world
                            .spawn((
                                VfxPlayer::new(h).looping(),
                                Name::new("check"),
                                Transform::from_xyz(0.0, 0.0, 3.0),
                            ))
                            .id(),
                    );
                }
                if let Some(e) = s.check
                    && world
                        .resource::<VfxSnapshot>()
                        .model
                        .player(e)
                        .is_some_and(|p| p.emitters.iter().all(|e| e.module_asset.is_some()))
                    && since > 30
                {
                    world.write_message(InspectorUiCommand::SelectVfx(e));
                    s.go(Phase::SaveEdit);
                } else if n > 600 {
                    s.failures.push("the temporary copy did not load".into());
                    s.go(Phase::PickFind);
                }
            }
            _ => {}
        },
        Phase::SaveEdit => {
            let Some(e) = s.check else {
                s.go(Phase::PickFind);
                return;
            };
            let asset = world
                .resource::<VfxSnapshot>()
                .model
                .player(e)
                .and_then(|p| p.emitters.first().and_then(|x| x.module_asset));
            match (since, asset) {
                (4, Some(a)) => {
                    world.write_message(InspectorUiCommand::Show(Panel::Particles));
                    world.write_message(InspectorUiCommand::SelectParticle(a));
                }
                (10, Some(_)) => {
                    // The categories of the Details panel start closed: open them all.
                    world.write_message(InspectorUiCommand::Details(DetailsCommand::ExpandAll));
                }
                (16, Some(a)) => {
                    let before = module_swirl(world, a);
                    s.ok(
                        before == Some(2.5),
                        format!("the variant's own swirl is 2.5 ({before:?}): inherited through the chain"),
                    );
                    if !set_swirl(world, 7.5) {
                        s.failures.push("no `swirl` control in the Particles panel".into());
                    }
                }
                (30, Some(a)) => {
                    let (now, dirty, list) = {
                        let d = world.resource::<ParticleDirty>();
                        (module_swirl(world, a), d.is_dirty(a), d.unsaved.get(&a).cloned())
                    };
                    s.ok(
                        now == Some(7.5)
                            && dirty
                            && list.as_deref() == Some(&["swirl".to_string()][..]),
                        format!("module edit: swirl 7.5, marked unsaved ({list:?})"),
                    );
                    shot(world, "particles_unsaved");
                    s.go(Phase::SaveClick);
                }
                _ if since > 60 => {
                    s.failures.push("the check module was not found".into());
                    s.go(Phase::PickFind);
                }
                _ => {}
            }
        }
        Phase::SaveClick => match since {
            0 => {
                let mut q = world.query::<(Entity, &ParticleSaveButton)>();
                let b = q.iter(world).find(|(_, b)| !b.save_as).map(|(e, _)| e);
                match b {
                    Some(entity) => {
                        world.trigger(Activate { entity });
                    }
                    None => s.failures.push("no Save button (a module of a file)".into()),
                }
            }
            12 => {
                let dir = assets_dir().join("vfx");
                let child = std::fs::read_to_string(dir.join("inspector_check.vfx.ron"))
                    .unwrap_or_default();
                let base = std::fs::read_to_string(dir.join("inspector_check_base.vfx.ron"))
                    .unwrap_or_default();
                let diff_lines =
                    child.lines().zip(s.child_text.lines()).filter(|(a, b)| a != b).count();
                s.ok(
                    child.contains("swirl: 7.5")
                        && child.starts_with("// A variant of")
                        && child.contains(&format!("inherits: \"{BASE_FILE}\""))
                        && diff_lines == 1,
                    format!("Save: the child file changed on {diff_lines} line (swirl 7.5), comments and `inherits:` kept"),
                );
                s.ok(base == s.base_text, "Save: the base file is byte for byte as it was");
                let (dirty, status) = {
                    let d = world.resource::<ParticleDirty>();
                    (d.unsaved.values().any(|v| !v.is_empty()), d.status.clone())
                };
                s.ok(
                    !dirty && status.starts_with("saved"),
                    format!("Save: marker cleared, `{status}`"),
                );
                s.go(Phase::SaveReload);
            }
            _ => {}
        },
        Phase::SaveReload => match since {
            0 => {
                // The file watcher is off in the example: reload by hand, and edit again at once.
                world.resource::<AssetServer>().reload(CHILD_FILE);
                set_swirl(world, 8.5);
            }
            n if n > 0 => {
                let saves = world.resource::<VfxSaves>();
                let (echoes, restored) = (saves.self_reloads, saves.restored_fields);
                if echoes >= 1 || n > 400 {
                    let asset = s.check.and_then(|e| {
                        world
                            .resource::<VfxSnapshot>()
                            .model
                            .player(e)
                            .and_then(|p| p.emitters.first().and_then(|x| x.module_asset))
                    });
                    let swirl = asset.and_then(|a| module_swirl(world, a));
                    s.ok(
                        echoes == 1 && swirl == Some(8.5),
                        format!("reload: the echo of our own save was recognized ({echoes}), the later edit survived (swirl {swirl:?}, {restored} field put back)"),
                    );
                    shot(world, "particles_saved");
                    s.go(Phase::Spawners);
                }
            }
            _ => {}
        },
        Phase::Spawners => {
            let Some(e) = s.check else {
                s.go(Phase::PickFind);
                return;
            };
            let first =
                |world: &World| {
                    world.resource::<VfxSnapshot>().model.player(e).and_then(|p| {
                        p.emitters.first().map(|x| (x.name.clone(), x.spawners.clone()))
                    })
                };
            let rate = |world: &World| {
                first(world)
                    .and_then(|(_, sp)| sp.first().and_then(|x| spawner_value(x, SpawnPart::Value)))
            };
            match since {
                0 => {
                    world.write_message(InspectorUiCommand::Show(Panel::Vfx));
                    world.write_message(InspectorUiCommand::SelectVfx(e));
                }
                14 => {
                    let controls = world.query::<&SpawnControl>().iter(world).count();
                    let r = rate(world);
                    s.ok(
                        controls >= 2 && r == Some(180.0),
                        format!("spawners: {controls} numbers to edit, the first emitter's rate is {r:?}"),
                    );
                    if let Some((emitter, _)) = first(world) {
                        cmd(
                            world,
                            VfxPanelCommand::SetSpawner {
                                emitter,
                                index: 0,
                                part: SpawnPart::Value,
                                value: 96.0,
                            },
                        );
                    }
                    // The player's own value becomes the effect's default.
                    cmd(
                        world,
                        VfxPanelCommand::SetParam(
                            "tint".into(),
                            ParamValue::Color(LinearRgba::new(0.1, 0.9, 0.2, 1.0)),
                        ),
                    );
                }
                18 => cmd(world, VfxPanelCommand::SetParamDefault("tint".into())),
                30 => {
                    let r = rate(world);
                    let unsaved: Vec<String> = world
                        .resource::<VfxSnapshot>()
                        .unsaved
                        .values()
                        .flatten()
                        .cloned()
                        .collect();
                    s.ok(
                        r == Some(96.0)
                            && unsaved.iter().any(|u| u.ends_with(".spawn"))
                            && unsaved.iter().any(|u| u == "params.tint"),
                        format!("spawners: the rate is 96 live and the marker names {unsaved:?}"),
                    );
                    scroll_to(world, Panel::Vfx, 900.0);
                    shot(world, "vfx_spawners");
                    cmd(world, VfxPanelCommand::Save);
                }
                46 => {
                    let dir = assets_dir().join("vfx");
                    let child =
                        std::fs::read_to_string(dir.join(CHILD_FILE.trim_start_matches("vfx/")))
                            .unwrap_or_default();
                    let base =
                        std::fs::read_to_string(dir.join(BASE_FILE.trim_start_matches("vfx/")))
                            .unwrap_or_default();
                    s.ok(
                        child.contains("Rate(per_second: 96.0)")
                            && child.contains("\"tint\": Color(Rgba(0.1, 0.9, 0.2, 1.0))")
                            && child.starts_with("// A variant of")
                            && child.contains(&format!("inherits: \"{BASE_FILE}\"")),
                        "Save: the spawner and the default are in the temporary copy, comments and `inherits:` kept",
                    );
                    s.ok(
                        base == s.base_text,
                        "Save: the base file is still byte for byte as it was",
                    );
                    cleanup();
                    s.go(Phase::PickFind);
                }
                _ => {}
            }
        }
        Phase::PickFind => match since {
            0 => {
                if let Some(e) = s.check.take() {
                    world.despawn(e);
                }
                world.write_message(InspectorUiCommand::Show(Panel::Vfx));
            }
            // The panel's commands skip the player that was just despawned (the snapshot still
            // lists it for a frame), so this reaches the demo players.
            1 => cmd(world, VfxPanelCommand::Play(false)),
            18 => capture(world, "pick"),
            n if n > 18 => {
                if let Some(c) = counts(world, "pick") {
                    s.target = c.brightest;
                    let cam = capture_camera(world);
                    if let Some(camera) = cam {
                        cmd(world, VfxPanelCommand::PickAt { camera, pixel: c.brightest });
                    }
                    s.go(Phase::PickWait);
                }
            }
            _ => {}
        },
        Phase::PickWait => {
            let picked = world.resource::<VfxSnapshot>().picked.clone();
            if let Some(p) = picked {
                let pos = p.floats("pos").unwrap_or_default();
                let mut cams = world
                    .query_filtered::<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>();
                let near = if let (Ok((cam, gt)), true) = (cams.single(world), pos.len() == 3) {
                    cam.world_to_viewport(gt, Vec3::new(pos[0], pos[1], pos[2]))
                        .ok()
                        .map(|v| v.distance(s.target))
                } else {
                    None
                };
                s.ok(
                    p.module == "curve_sparks"
                        && p.attribute("size_over_life").is_none()
                        && p.attribute("color").is_some()
                        && near.is_some_and(|d| d < 70.0),
                    format!(
                        "picker: a `{}` glint (slot {}, instance {}) {:.0} px from the click, {} under the pixel",
                        p.module, p.slot, p.instance_row, near.unwrap_or(-1.0), p.candidates
                    ),
                );
                scroll_to(world, Panel::Vfx, 4000.0);
                shot(world, "vfx_picked");
                cmd(world, VfxPanelCommand::FreezePicked);
                s.go(Phase::Diag);
            } else if since > 120 {
                s.failures.push("the picker found nothing near the brightest pixel".into());
                s.go(Phase::Diag);
            }
        }
        Phase::Diag => match since {
            4 => {
                let status = world.resource::<VfxPanelState>().status.clone();
                let owner_paused = player_times(world).iter().all(|(_, p)| *p);
                s.ok(owner_paused && status.contains("paused"), format!("freeze: `{status}`"));
                cmd(world, VfxPanelCommand::ClearPick);
                cmd(world, VfxPanelCommand::Play(true));
            }
            10 => {
                let (types, lines) = {
                    let snap = world.resource::<VfxSnapshot>();
                    (
                        snap.model.types.clone(),
                        snap.model
                            .types
                            .iter()
                            .map(bevy_prism::inspector::panels::vfx::type_lines)
                            .collect::<Vec<_>>(),
                    )
                };
                s.ok(
                    // A type with no instance running (its player restarted, or finished) records no
                    // dispatch: the covered slices follow the live ones (prism-9g0.34).
                    types.len() >= 3
                        && types.iter().all(|t| {
                            t.diag.slices_total > 0
                                && (t.diag.dispatches > 0 || t.diag.slices_used == 0)
                        })
                        && types.iter().filter(|t| t.diag.dispatches > 0).count() >= 2
                        && lines.iter().all(|l| l.contains("slices")),
                    format!(
                        "diagnostics: {} emitter types, e.g. `{}`",
                        types.len(),
                        lines.first().map(|l| l.lines().next().unwrap_or("")).unwrap_or("")
                    ),
                );
                scroll_to(world, Panel::Vfx, 700.0);
                shot(world, "vfx_diagnostics");
                s.go(Phase::Nan);
            }
            _ => {}
        },
        Phase::Nan => match since {
            0 => {
                super::spawn_glitch(world, Vec3::new(0.0, 0.9, 3.0));
                cmd(world, VfxPanelCommand::NanCheck(true));
            }
            50 => {
                let report = world.resource::<ParticleNanReport>().clone();
                let bad = report.first_bad().cloned();
                let count = |n: &str| {
                    bad.as_ref()
                        .and_then(|t| t.attributes.iter().find(|a| a.name == n))
                        .map_or(0, |a| a.count)
                };
                s.ok(
                    bad.as_ref().is_some_and(|t| t.module == "glitch" && t.bad_particles == 120)
                        && count("pos") == 40
                        && count("custom") == 40
                        && count("size") == 40
                        && report.types.iter().filter(|t| t.bad_particles > 0).count() == 1,
                    format!(
                        "NaN check: only `glitch` is bad: 120 particles (pos {}, custom {}, size {}); the other {} types are clean",
                        count("pos"),
                        count("custom"),
                        count("size"),
                        report.types.len().saturating_sub(1)
                    ),
                );
                scroll_to(world, Panel::Vfx, 4000.0);
                shot(world, "vfx_nan_report");
                cmd(world, VfxPanelCommand::HighlightNan(true));
                s.go(Phase::NanHighlight);
            }
            _ => {}
        },
        Phase::NanHighlight => match since {
            24 => capture(world, "nan"),
            n if n > 24 => {
                if let Some(c) = counts(world, "nan") {
                    s.ok(
                        c.magenta > 10,
                        format!(
                            "highlight: {} magenta px where the bad particles were repaired",
                            c.magenta
                        ),
                    );
                    shot(world, "vfx_nan_highlight");
                    cmd(world, VfxPanelCommand::NanCheck(false));
                    cmd(world, VfxPanelCommand::HighlightNan(false));
                    world
                        .write_message(ViewCommand::Set(ViewSelection::Prism(DebugView::Overdraw)));
                    s.go(Phase::Overdraw);
                }
            }
            _ => {}
        },
        Phase::Overdraw => match since {
            70 => capture(world, "overdraw"),
            n if n > 70 => {
                if let Some(c) = counts(world, "overdraw") {
                    let floor = ground(world, "overdraw", LEFT + Vec3::new(0.0, 0.0, 6.0))
                        .map_or(0.0, |g| g.red);
                    s.ok(
                        c.max_luma > 0.45 && c.max_luma > floor * 2.5,
                        format!(
                            "overdraw: the dense core is {:.2} against {floor:.2} for a single layer of ground",
                            c.max_luma
                        ),
                    );
                    shot(world, "vfx_overdraw");
                    world.write_message(ViewCommand::Set(ViewSelection::Prism(DebugView::Lit)));
                    s.go(Phase::Timeline);
                }
            }
            _ => {}
        },
        Phase::Timeline => {
            let mut q = world.query::<(Entity, &Name)>();
            let left = q.iter(world).find(|(_, n)| n.as_str() == "demo-left").map(|(e, _)| e);
            let times = |world: &mut World| player_times(world);
            match since {
                0 => {
                    if let Some(e) = left {
                        world.write_message(InspectorUiCommand::SelectVfx(e));
                    }
                }
                // The diagnostics let the demo play again: freeze it, then step.
                2 => cmd(world, VfxPanelCommand::Play(false)),
                8 => {
                    s.step_from = times(world).first().map_or(0.0, |t| t.0);
                    cmd(world, VfxPanelCommand::StepFrame);
                }
                24 => {
                    let t = times(world);
                    s.ok(
                        t.len() == 2
                            && t.iter().all(|(c, paused)| *paused && (c - (s.step_from + FRAME_STEP)).abs() < 1e-4),
                        format!("timeline: one step moved both players from {:.4} s by one frame ({t:?})", s.step_from),
                    );
                    cmd(world, VfxPanelCommand::LoopBounds(0.5, 1.0));
                    cmd(world, VfxPanelCommand::Loop(true));
                    s.loop_last = 0.0;
                }
                n if (26..220).contains(&n) => {
                    let t = times(world).first().map_or(0.0, |t| t.0);
                    s.loop_max = s.loop_max.max(t);
                    if t < s.loop_last - 0.2 {
                        s.loop_wraps += 1;
                    }
                    s.loop_last = t;
                }
                220 => {
                    s.ok(
                        s.loop_wraps >= 2 && s.loop_max < 1.0 + 0.11,
                        format!(
                            "timeline: the looped range 0.5..1.0 s went back to its start {} times and never ran past {:.2} s",
                            s.loop_wraps, s.loop_max
                        ),
                    );
                    cmd(world, VfxPanelCommand::Loop(false));
                    // Back to the dense moment the next checks (and the screenshots) use.
                    cmd(world, VfxPanelCommand::Seek(2.0));
                }
                260 => s.go(Phase::World),
                _ => {}
            }
        }
        Phase::World => {
            let step_mover = |world: &mut World, mover: Option<Entity>| {
                if let Some(mut t) = mover.and_then(|e| world.get_mut::<Transform>(e)) {
                    t.translation.x += FRAME_STEP;
                }
            };
            match since {
                0 => {
                    s.mover = Some(
                        world
                            .spawn((
                                ParticleCollider::sphere(0.3)
                                    .on_layers(ParticleLayers::layer(3))
                                    .with_tag(2),
                                Name::new("script-mover"),
                                Transform::from_xyz(-3.0, 0.3, 1.0),
                            ))
                            .id(),
                    );
                    cmd(world, VfxPanelCommand::Gizmos(true));
                }
                n if (1..40).contains(&n) => step_mover(world, s.mover),
                40 => {
                    let objs = world.resource::<VfxSnapshot>().world.clone();
                    let mover = objs.iter().find(|o| Some(o.entity) == s.mover);
                    let lines: Vec<String> = objs.iter().map(world_line).collect();
                    s.ok(
                        objs.len() >= 4
                            && mover.is_some_and(|m| {
                                m.tag == Some(2)
                                    && m.layers == ParticleLayers::layer(3)
                                    && (m.velocity.x - 1.0).abs() < 0.08
                            }),
                        format!(
                            "world: {} colliders and fields listed; the moving one: {:?}",
                            objs.len(),
                            lines.iter().find(|l| l.contains("script-mover"))
                        ),
                    );
                    shot(world, "vfx_gizmos");
                    let model = &world.resource::<VfxSnapshot>().model;
                    let (state, update) = (
                        model.gpu_state,
                        model
                            .types
                            .iter()
                            .filter_map(|t| t.gpu)
                            .map(|g| g.update)
                            .fold(0.0, f64::max),
                    );
                    s.ok(
                        state == GpuTimingState::Unsupported || (state == GpuTimingState::On && update > 0.0),
                        format!("GPU: timings {state:?}, the busiest type's spawn+update takes {update:.3} ms"),
                    );
                    scroll_to(world, Panel::Vfx, 1500.0);
                    shot(world, "vfx_gpu_world");
                    cmd(world, VfxPanelCommand::Gizmos(false));
                    capture(world, "ground_full");
                }
                50 => {
                    s.ground_full = ground(world, "ground_full", LEFT + Vec3::new(0.0, 0.0, 2.5));
                    cmd(world, VfxPanelCommand::ParticlesOnly(true));
                }
                60 => capture(world, "ground_ponly"),
                80 => {
                    let only = ground(world, "ground_ponly", LEFT + Vec3::new(0.0, 0.0, 2.5));
                    let lit = |c: LinearRgba| c.red.max(c.green).max(c.blue);
                    let (full, only_l) = (s.ground_full.map_or(0.0, lit), only.map_or(1.0, lit));
                    s.ok(
                        full > 0.02 && only_l < full * 0.25,
                        format!("particles only: the ground is {full:.3} with everything and {only_l:.3} without the other meshes"),
                    );
                    shot(world, "vfx_particles_only");
                    cmd(world, VfxPanelCommand::ParticlesOnly(false));
                    if let Some(e) = s.mover.take() {
                        world.despawn(e);
                    }
                }
                100 => s.go(Phase::Finish),
                _ => {}
            }
        }
        Phase::Finish => {
            cleanup();
            s.phase = Phase::Done;
            s.done = true;
        }
        Phase::Done => {}
    }
}
