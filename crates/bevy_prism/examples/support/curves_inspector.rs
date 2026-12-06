//! Inspector script of the `particle_curves` example: with `--features inspector` and
//! `PRISM_INSPECTOR_CHECK=1`, opens the Particles panel and edits the module through the widgets'
//! real events, checking **by pixels** that the rendered particles change:
//!
//! 1. the panel lists the module and builds a control for each field;
//! 2. **curve**: a pointer drag on a key handle and then the key's value field raise the middle of
//!    `size_over_life`; the module's curve changes and the lit area of the render grows;
//! 3. **gradient**: a click on the unfolded strip adds a stop and the picker's hex field recolors
//!    it; the module's gradient changes and the render turns green;
//! 4. **segments, tangents, undo and the clipboard** (prism-9g0.20, .21): while the render turns
//!    over after the curve edit, a segment becomes a `Step`, another a `Hermite` one whose tangent
//!    handle is dragged, the curve is copied, three undos bring back the plain curve (one of them
//!    through a real Ctrl+Z key event) and a paste brings the copy again, which one more undo
//!    removes: the render check that follows still sees the plain curve;
//! 5. **HDR** (prism-9g0.22): during the gradient's turnover a stop is set to 5.0 (the strip clips
//!    it: the handle's edge turns orange and the panel names the peak), `Fit` sets the strip's
//!    exposure, and an undo restores the green stop;
//! 6. **no rebuild**: the `prism_*` pipelines are the same set, all `Ok`, before and after.
//!
//! The scene runs on the fixed 1/60 s step, so every wait is a number of frames that means the
//! same simulated time at any frame rate. `PRISM_INSPECTOR_SHOTS=<folder>` saves a PNG of the panel
//! at each step (from the presentation image, which works with the screen locked).

use std::time::Duration;

use bevy::camera::NormalizedRenderTarget;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusLost, FocusedInput};
use bevy::picking::backend::HitData;
use bevy::picking::events::{
    Pointer, PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerPress,
};
use bevy::picking::pointer::{Location, PointerButton, PointerId};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::text::{EditableText, TextEdit};
use bevy::ui_widgets::{Activate, ValueChange};
use bevy_prism::example::ExampleCaptures;
use bevy_prism::inspector::panels::particles::{ParticleField, ParticleSnapshot, SweepCheck};
use bevy_prism::inspector::widgets::GradientEditor;
use bevy_prism::inspector::widgets::color_picker::{ColorChange, ColorPicker};
use bevy_prism::inspector::widgets::curve_editor::CurveEditorIds;
use bevy_prism::inspector::widgets::curve_editor::KeyHandle;
use bevy_prism::inspector::widgets::editing::EditorClipboard;
use bevy_prism::inspector::widgets::gradient_editor::GradientEditorIds;
use bevy_prism::inspector::widgets::gradient_editor::{StopHandle, peak};
use bevy_prism::inspector::{DetailsCommand, InspectorUi, InspectorUiCommand, Panel};
use bevy_prism::inspector_core::{PipelineStatus, PrismPipelines};
use bevy_prism::particles::Interpolation;

use super::CurveSparks;

/// Frames of the fixed step the column needs to fill (a few lives).
const START: u32 = 300;
/// Frames the render needs to turn over after an edit (a life is 1.5 s = 90 frames).
const TURNOVER: u32 = 130;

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
    before: Option<Measure>,
    after_curve: Option<Measure>,
    pipelines: Vec<(String, bool)>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Open,
    Populated,
    Unfold,
    WaitBefore,
    CurveEdit,
    WaitCurve,
    GradientEdit,
    WaitGradient,
    Finish,
    Done,
}

/// What a capture is measured as: pixels that are lit, and the mean color of those.
#[derive(Clone, Copy, Debug)]
struct Measure {
    lit: u32,
    mean: LinearRgba,
}

impl Measure {
    /// How much greener than red the lit pixels are.
    fn green_over_red(&self) -> f32 {
        self.mean.green / self.mean.red.max(1e-4)
    }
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

/// Scrolls the Particles panel to `y` px (the editors are below the fold).
fn scroll_to(world: &mut World, y: f32) {
    let area = world.resource::<InspectorUi>().scroll_area(Panel::Particles);
    if let Some(mut p) = area.and_then(|a| world.get_mut::<ScrollPosition>(a)) {
        p.y = y;
    }
}

fn capture(world: &mut World, name: &str) {
    world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
        let mut cmd = w.commands();
        caps.request(&mut cmd, name);
    });
}

fn measure(world: &World, name: &str) -> Option<Measure> {
    let img = world.resource::<ExampleCaptures>().get(name)?;
    let (mut lit, mut sum) = (0u32, Vec3::ZERO);
    for y in (0..img.height()).step_by(2) {
        for x in (0..img.width()).step_by(2) {
            let Ok(c) = img.get_color_at(x, y) else { continue };
            let c = c.to_linear();
            if c.red.max(c.green).max(c.blue) > 0.08 {
                lit += 1;
                sum += Vec3::new(c.red, c.green, c.blue);
            }
        }
    }
    let m = if lit == 0 { Vec3::ZERO } else { sum / lit as f32 };
    Some(Measure { lit, mean: LinearRgba::rgb(m.x, m.y, m.z) })
}

fn pointer() -> Pointer {
    Pointer::new(
        PointerId::Mouse,
        Location {
            target: NormalizedRenderTarget::None { width: 1, height: 1 },
            position: Vec2::ZERO,
        },
    )
}

fn hit(position: Option<Vec3>) -> HitData {
    HitData::new(Entity::PLACEHOLDER, 0.0, position, None)
}

fn click(world: &mut World, entity: Entity, at: Option<Vec3>) {
    world.trigger(PointerClick {
        entity,
        pointer: pointer(),
        button: PointerButton::Primary,
        hit: hit(at),
        duration: Duration::from_millis(60),
        count: 1,
    });
}

/// Press, drag by `distance` px (in two steps) and release: what the mouse does on a handle.
fn drag(world: &mut World, entity: Entity, distance: Vec2) {
    let button = PointerButton::Primary;
    world.trigger(PointerPress { entity, pointer: pointer(), button, hit: hit(None), count: 1 });
    world.trigger(PointerDragStart { entity, pointer: pointer(), button, hit: hit(None) });
    for k in [0.5, 1.0] {
        world.trigger(PointerDrag {
            entity,
            pointer: pointer(),
            button,
            distance: distance * k,
            delta: distance * 0.5,
        });
    }
    world.trigger(PointerDragEnd { entity, pointer: pointer(), button, distance });
}

/// The key handles of the curve editor `root`, in key order.
fn key_handles(world: &mut World, root: Entity) -> Vec<Entity> {
    let mut q = world.query::<(Entity, &KeyHandle)>();
    let mut v: Vec<_> =
        q.iter(world).filter(|(_, h)| h.editor == root).map(|(e, h)| (h.index, e)).collect();
    v.sort();
    v.into_iter().map(|x| x.1).collect()
}

/// A key press on `focused`, as the keyboard dispatch sends it.
fn key(world: &mut World, focused: Entity, code: KeyCode, logical: Key) {
    let window = {
        let mut q = world.query_filtered::<Entity, With<Window>>();
        q.iter(world).next().unwrap_or(Entity::PLACEHOLDER)
    };
    world.trigger(FocusedInput::new(
        focused,
        KeyboardInput {
            key_code: code,
            logical_key: logical,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        },
        window,
    ));
}

/// The widget root of the field `name` that has the component `C`.
fn field_root<C: Component>(world: &mut World, name: &str) -> Option<Entity> {
    let mut q = world.query::<(Entity, &ParticleField, &C)>();
    q.iter(world).find(|(_, f, _)| f.name == name).map(|(e, _, _)| e)
}

fn module(world: &World) -> Option<&CurveSparks> {
    let assets = world.resource::<Assets<CurveSparks>>();
    assets.iter().next().map(|(_, m)| m)
}

fn pipelines(world: &World) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = world
        .resource::<PrismPipelines>()
        .list()
        .into_iter()
        .map(|p| (p.label, p.state == PipelineStatus::Ok))
        .collect();
    v.sort();
    v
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
        // 0 on the first frame of a phase.
        (s.phase, frame - s.mark.max(START - 1) - 1)
    };
    match phase {
        Phase::Open => {
            if since == 0 {
                world.write_message(InspectorUiCommand::Show(Panel::Particles));
            } else if since == 8 {
                // The categories of the Details panel start closed (collapsed means not spawned):
                // the script opens them all, like a click on each header.
                world.write_message(InspectorUiCommand::Details(DetailsCommand::ExpandAll));
            } else if since >= 16 {
                world.resource_mut::<InspectorScript>().go(Phase::Populated);
            }
        }
        Phase::Populated => {
            shot(world, "particles_panel");
            let rows = world.resource::<ParticleSnapshot>().rows.len();
            let fields = world.resource::<ParticleSnapshot>().fields.len();
            let controls = {
                let mut q = world.query::<&ParticleField>();
                q.iter(world).count()
            };
            let selected = world.resource::<InspectorUi>().particle.is_some();
            let mut s = world.remove_resource::<InspectorScript>().unwrap();
            s.ok(
                rows == 1 && selected,
                format!("Particles: {rows} module asset listed and selected"),
            );
            // 5 numbers/sliders + 1 color + curve + gradient.
            s.ok(
                fields == 8 && controls >= 8,
                format!("Particles: {fields} fields in the schema, {controls} controls built"),
            );
            world.insert_resource(s);
            // A sweeping preview marker in the shots.
            let sweep = {
                let mut q = world.query_filtered::<Entity, With<SweepCheck>>();
                q.iter(world).next()
            };
            if let Some(e) = sweep {
                world.trigger(ValueChange { source: e, value: true, is_final: true });
            }
            world.resource_mut::<InspectorScript>().go(Phase::Unfold);
        }
        Phase::Unfold => {
            // Unfold the curve editor with the header click, and measure the "before" render.
            if since == 4 {
                match field_root::<CurveEditorIds>(world, "size_over_life")
                    .and_then(|e| world.get::<CurveEditorIds>(e).map(|i| i.header))
                {
                    Some(header) => click(world, header, None),
                    None => world
                        .resource_mut::<InspectorScript>()
                        .failures
                        .push("no curve editor for `size_over_life`".into()),
                }
                capture(world, "pc_before");
                world.resource_mut::<InspectorScript>().go(Phase::WaitBefore);
            }
        }
        Phase::WaitBefore => {
            let Some(m) = measure(world, "pc_before") else {
                if since > 200 {
                    world.resource_mut::<InspectorScript>().failures.push("no capture".into());
                    world.resource_mut::<InspectorScript>().go(Phase::Finish);
                }
                return;
            };
            let p = pipelines(world);
            let mut s = world.remove_resource::<InspectorScript>().unwrap();
            s.ok(m.lit > 500, format!("render: {} lit px, mean {:?}", m.lit, m.mean));
            s.ok(
                p.iter().any(|(l, _)| l.contains("std_particle")) && p.iter().all(|(_, ok)| *ok),
                format!("pipelines: {} prism_* pipelines, all Ok, before the edits", p.len()),
            );
            s.before = Some(m);
            s.pipelines = p;
            s.go(Phase::CurveEdit);
            world.insert_resource(s);
        }
        Phase::CurveEdit => {
            let Some(root) = field_root::<CurveEditorIds>(world, "size_over_life") else {
                world.resource_mut::<InspectorScript>().failures.push("curve editor gone".into());
                world.resource_mut::<InspectorScript>().go(Phase::Finish);
                return;
            };
            let ids = world.get::<CurveEditorIds>(root).unwrap().clone();
            match since {
                0 => scroll_to(world, 290.0),
                4 => shot(world, "particles_curve_open"),
                6 => {
                    // Drag the middle key's handle up 40 px.
                    let handles: Vec<Entity> = { key_handles(world, root) };
                    let m = module(world).map(|m| m.size_over_life.key_list().to_vec());
                    world
                        .resource_mut::<InspectorScript>()
                        .notes
                        .push(format!("curve before: {m:?}"));
                    if handles.len() == 3 {
                        drag(world, handles[1], Vec2::new(0.0, -40.0));
                    } else {
                        world
                            .resource_mut::<InspectorScript>()
                            .failures
                            .push(format!("expected 3 key handles, found {}", handles.len()));
                    }
                }
                10 => {
                    let k = module(world).map(|m| m.size_over_life.key_list().to_vec());
                    let ok = k.as_ref().is_some_and(|k| {
                        k.len() == 3 && k[1].1 > 1.2 && k[0] == (0.0, 0.1) && k[2] == (1.0, 0.15)
                    });
                    world.resource_mut::<InspectorScript>().ok(
                        ok,
                        format!("curve: dragging the middle key raised it in the module ({k:?})"),
                    );
                    // The numeric field sets the exact value.
                    world.trigger(ValueChange {
                        source: ids.key_value,
                        value: 2.4f32,
                        is_final: true,
                    });
                }
                14 => {
                    let k = module(world).map(|m| m.size_over_life.key_list().to_vec());
                    let ok =
                        k.as_ref().is_some_and(|k| k.len() == 3 && (k[1].1 - 2.4).abs() < 1e-4);
                    world
                        .resource_mut::<InspectorScript>()
                        .ok(ok, format!("curve: the value field sets the key to 2.4 ({k:?})"));
                    shot(world, "particles_curve_edited");
                }
                // While the render turns over: segments, tangents, undo and the clipboard on the
                // curve, all undone before the capture at the end of this phase.
                20 => {
                    let hs = key_handles(world, root);
                    if hs.len() == 3 {
                        world.trigger(PointerPress {
                            entity: hs[1],
                            pointer: pointer(),
                            button: PointerButton::Primary,
                            hit: hit(None),
                            count: 1,
                        });
                        world.trigger(Activate { entity: ids.segments[3] });
                    }
                }
                22 => {
                    let c = module(world).map(|m| m.size_over_life.clone());
                    let ok = c.as_ref().is_some_and(|c| {
                        c.segment_override(1) == Some(Interpolation::Step)
                            && c.sample(0.9) == c.key_list()[1].1
                    });
                    world.resource_mut::<InspectorScript>().ok(
                        ok,
                        "curve: the segment after the middle key became a Step (it holds 2.4 to the end)",
                    );
                    let hs = key_handles(world, root);
                    world.trigger(PointerPress {
                        entity: hs[0],
                        pointer: pointer(),
                        button: PointerButton::Primary,
                        hit: hit(None),
                        count: 1,
                    });
                    world.trigger(Activate { entity: ids.segments[4] });
                }
                26 => {
                    let shown = world.get::<Node>(ids.tangent_handles[1]).map(|n| n.display);
                    world.resource_mut::<InspectorScript>().ok(
                        shown == Some(Display::Flex),
                        format!("curve: a Hermite segment shows its tangent handle ({shown:?})"),
                    );
                    drag(world, ids.tangent_handles[1], Vec2::new(10.0, -24.0));
                }
                30 => {
                    let t = module(world).and_then(|m| m.size_over_life.explicit_tangents(0));
                    world.resource_mut::<InspectorScript>().ok(
                        t.is_some_and(|(a, b)| a == b && a > 0.5),
                        format!("curve: dragging the tangent handle set the key's slope ({t:?})"),
                    );
                    shot(world, "particles_curve_tangents");
                    world.trigger(Activate { entity: ids.copy });
                }
                32 => {
                    let copied = world.resource::<EditorClipboard>().curve.clone();
                    let same = copied.as_ref() == module(world).map(|m| &m.size_over_life);
                    world.resource_mut::<InspectorScript>().ok(
                        same && copied.is_some_and(|c| c.has_extras()),
                        "curve: Copy put the edited curve (with its Step and Hermite segments) on the clipboard",
                    );
                    // Three steps were made (the Step, the Hermite, the tangent drag): the buttons
                    // undo two, a real Ctrl+Z key event on the plot the third.
                    world.trigger(Activate { entity: ids.undo });
                    world.trigger(Activate { entity: ids.undo });
                    world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::ControlLeft);
                    key(world, ids.plot, KeyCode::KeyZ, Key::Character("z".into()));
                    world.resource_mut::<ButtonInput<KeyCode>>().release(KeyCode::ControlLeft);
                }
                36 => {
                    let c = module(world).map(|m| m.size_over_life.clone());
                    let ok = c.as_ref().is_some_and(|c| {
                        !c.has_extras()
                            && c.key_list().len() == 3
                            && (c.key_list()[1].1 - 2.4).abs() < 1e-4
                    });
                    world.resource_mut::<InspectorScript>().ok(
                        ok,
                        "curve: three undos (two buttons, one Ctrl+Z) restored the plain 2.4 curve",
                    );
                    world.trigger(Activate { entity: ids.paste });
                }
                40 => {
                    let has = module(world).is_some_and(|m| m.size_over_life.has_extras());
                    world.resource_mut::<InspectorScript>().ok(
                        has,
                        "curve: Paste brought the copied curve back (Step and Hermite included)",
                    );
                    world.trigger(Activate { entity: ids.undo });
                }
                44 => {
                    let plain = module(world).is_some_and(|m| !m.size_over_life.has_extras());
                    world.resource_mut::<InspectorScript>().ok(
                        plain,
                        "curve: undoing the paste left the plain curve for the render check",
                    );
                }
                s if s == 14 + TURNOVER => {
                    capture(world, "pc_curve");
                    world.resource_mut::<InspectorScript>().go(Phase::WaitCurve);
                }
                _ => {}
            }
        }
        Phase::WaitCurve => {
            let Some(m) = measure(world, "pc_curve") else {
                return;
            };
            let mut s = world.remove_resource::<InspectorScript>().unwrap();
            let before = s.before.expect("measured before");
            let ratio = m.lit as f32 / before.lit.max(1) as f32;
            s.ok(
                ratio > 1.3,
                format!(
                    "render: lit area x{ratio:.2} after the curve edit ({} -> {} px)",
                    before.lit, m.lit
                ),
            );
            s.after_curve = Some(m);
            s.go(Phase::GradientEdit);
            world.insert_resource(s);
        }
        Phase::GradientEdit => {
            let (Some(curve), Some(grad)) = (
                field_root::<CurveEditorIds>(world, "size_over_life"),
                field_root::<GradientEditorIds>(world, "color_over_life"),
            ) else {
                world.resource_mut::<InspectorScript>().failures.push("editors gone".into());
                world.resource_mut::<InspectorScript>().go(Phase::Finish);
                return;
            };
            let cids = world.get::<CurveEditorIds>(curve).unwrap().clone();
            let gids = world.get::<GradientEditorIds>(grad).unwrap().clone();
            match since {
                0 => {
                    // Fold the curve, unfold the gradient (a click on the strip), and add a stop at
                    // the middle with another click.
                    click(world, cids.header, None);
                    click(world, gids.strip, Some(Vec3::ZERO));
                }
                4 => {
                    click(world, gids.strip, Some(Vec3::ZERO));
                }
                8 => {
                    let n = module(world).map_or(0, |m| m.color_over_life.key_list().len());
                    let sel = world.get::<GradientEditor>(grad).map(|g| g.selected);
                    world.resource_mut::<InspectorScript>().ok(
                        n == 4 && sel == Some(2),
                        format!("gradient: a click on the strip added a stop ({n} stops, selected {sel:?})"),
                    );
                    // Recolor it through the picker's hex field, as typing and leaving it does.
                    let hex = world.get::<ColorPicker>(gids.picker).map(|p| p.hex_input());
                    if let Some(hex) = hex
                        && let Some(mut t) = world.get_mut::<EditableText>(hex)
                    {
                        t.queue_edit(TextEdit::SelectAll);
                        t.queue_edit(TextEdit::Insert("#10FF60".into()));
                    }
                }
                10 => {
                    let hex = world.get::<ColorPicker>(gids.picker).map(|p| p.hex_input());
                    if let Some(hex) = hex {
                        world.trigger(FocusLost { entity: hex });
                    }
                }
                14 => {
                    let stops = module(world).map(|m| m.color_over_life.key_list().to_vec());
                    let ok = stops.as_ref().is_some_and(|s| {
                        s.len() == 4 && s[2].0 == 0.5 && s[2].1.green > 0.9 && s[2].1.red < 0.2
                    });
                    world.resource_mut::<InspectorScript>().ok(
                        ok,
                        format!(
                            "gradient: the picker recolored the new stop green ({:?})",
                            stops.map(|s| s[2])
                        ),
                    );
                    scroll_to(world, 330.0);
                    shot(world, "particles_gradient_open");
                }
                // While the render turns over: an HDR stop, the exposure, an undo.
                20 => {
                    world.trigger(ColorChange {
                        entity: gids.picker,
                        value: LinearRgba::new(5.0, 0.2, 0.1, 1.0),
                        is_final: true,
                    });
                }
                24 => {
                    let p = module(world).map_or(0.0, |m| peak(&m.color_over_life));
                    let orange = {
                        let mut q = world.query::<(&StopHandle, &BorderColor)>();
                        q.iter(world)
                            .find(|(h, _)| h.editor == grad && h.index == 2)
                            .map(|(_, b)| b.top.to_srgba())
                    };
                    world.resource_mut::<InspectorScript>().ok(
                        p >= 5.0 && orange.is_some_and(|c| c.red > 0.9 && c.blue < 0.3),
                        format!("gradient: an HDR stop (peak {p}) gets an orange handle edge ({orange:?})"),
                    );
                    shot(world, "particles_gradient_hdr");
                    world.trigger(Activate { entity: gids.fit });
                }
                28 => {
                    let e = world.get::<GradientEditor>(grad).map(|g| g.exposure);
                    world.resource_mut::<InspectorScript>().ok(
                        e.is_some_and(|e| (e + 5f32.log2()).abs() < 0.02),
                        format!("gradient: Fit set the strip's exposure to -log2(peak) ({e:?})"),
                    );
                    shot(world, "particles_gradient_fitted");
                    world.trigger(Activate { entity: gids.undo });
                    if let Some(mut g) = world.get_mut::<GradientEditor>(grad) {
                        g.exposure = 0.0;
                    }
                }
                32 => {
                    let green = module(world).is_some_and(|m| {
                        let s = m.color_over_life.key_list();
                        s.len() == 4 && s[2].1.green > 0.9 && peak(&m.color_over_life) <= 1.0
                    });
                    world.resource_mut::<InspectorScript>().ok(
                        green,
                        "gradient: the undo brought the green stop back before the render check",
                    );
                }
                s if s == 14 + TURNOVER => {
                    capture(world, "pc_gradient");
                    world.resource_mut::<InspectorScript>().go(Phase::WaitGradient);
                }
                _ => {}
            }
        }
        Phase::WaitGradient => {
            let Some(m) = measure(world, "pc_gradient") else {
                return;
            };
            let mut s = world.remove_resource::<InspectorScript>().unwrap();
            let before = s.after_curve.expect("measured after the curve edit");
            let (a, b) = (before.green_over_red(), m.green_over_red());
            s.ok(
                b > a * 1.5,
                format!(
                    "render: green/red of the lit pixels {a:.2} -> {b:.2} after the gradient edit"
                ),
            );
            s.go(Phase::Finish);
            world.insert_resource(s);
        }
        Phase::Finish => {
            let p = pipelines(world);
            let mut s = world.remove_resource::<InspectorScript>().unwrap();
            s.ok(
                p == s.pipelines && p.iter().all(|(_, ok)| *ok),
                format!(
                    "pipelines: the same {} prism_* pipelines, all Ok, after the edits (no rebuild)",
                    p.len()
                ),
            );
            s.phase = Phase::Done;
            s.done = true;
            world.insert_resource(s);
        }
        Phase::Done => {}
    }
}
