//! `gradient_editor`: edits a `ParticleGradient` (the `#[gradient]` fields of a particle module).
//!
//! **Inline**, a strip of the gradient over a checkerboard (so alpha is visible) with a one-line
//! summary; **unfolded in place** (see [`curve_editor`](super::curve_editor) for why) it adds the
//! stop handles under the strip, the selected stop's color in the [color
//! picker](super::color_picker) (swatch popup, hex, the linear HDR row and alpha), a position
//! field, presets and "reverse".
//!
//! ```text
//!  [██▓▓▒▒░░ strip over a checkerboard ░░▒▒▓▓██]   <- click: unfolds; unfolded: adds a stop
//!    ▲      ▲            ▲                  ▲       <- stop handles: drag to move (they reorder)
//!  3 stops · click to fold
//!  [Fire][Smoke][White to clear][Rainbow]   [Reverse]
//!  stop 2/3  position [0.200]  [Delete stop]
//!  [swatch] [#FF6619]  [linear]                      <- the color picker of the selected stop
//! ```
//!
//! # Interaction
//!
//! | Gesture | Effect |
//! |---|---|
//! | click the strip | folded: unfolds. Unfolded: adds a stop there, colored as the gradient is at that point (the look does not change) |
//! | press / drag a handle | selects / moves the stop; passing another stop reorders them; **Shift** snaps `t` to 0.05 |
//! | `Delete` / `Backspace` (strip focused), right-click a handle, or the button | removes the selected stop; the last stop is never removed |
//! | Tab | focuses the strip (Shift+Tab leaves it) |
//! | left / right arrows (strip focused) | nudge the selected stop in `t`; **Shift** moves by the grid step (0.05), otherwise a tenth of it |
//! | `[` / `]` (strip focused) | select the previous / next stop |
//! | Ctrl or Cmd + Z, + Shift + Z (or Y) | undo and redo (the buttons too): a drag, or a color dragged in the picker, is one step; 100 steps are kept |
//! | Ctrl or Cmd + C / V | copy this gradient / paste the copied one (the buttons too); the clipboard ([`EditorClipboard`]) is shared by all gradient editors |
//! | the exposure field and `Fit` | the strip's exposure in stops (EV): **display only**, the stops keep their values |
//! | the position field | numeric `t` of the selected stop |
//! | the color picker | the selected stop's color (**linear**, with alpha; HDR above 1 in the linear row) |
//! | presets, Reverse | replace the gradient / mirror it |
//!
//! # HDR stops
//!
//! A stop above 1 (an emissive 5.0) is stored as it is, and the picker's linear row edits it, but a
//! strip can only show 0 to 1: a clipped part of the strip gets an **orange band along its top
//! edge**, a clipped stop's handle an **orange edge**, and the summary says the peak. The
//! **exposure** (EV, a multiplier of 2^EV on what the strip draws) brings the strip back into
//! range to see the shape of an HDR ramp; `Fit` sets it to the peak, so the brightest value is
//! just white. It changes only the drawing.
//!
//! # Color space
//!
//! Stops are **linear** `LinearRgba`, like the module's `ParticleGradient`. The strip shader outputs the
//! baked table's linear values (the UI target is sRGB, so the display is gamma-encoded by the
//! hardware, the same transfer function [`color_picker`](super::color_picker) uses for its
//! swatch); the handles' swatches go through [`linear_to_color`] of the color picker.
//! The strip shows [`ParticleGradient::bake`], the table the simulation samples, so what you see is what
//! the GPU reads (and the table is [`ParticleGradient::sample`] at its 64 sample points).
//!
//! # Use
//!
//! [`spawn_gradient_editor`] builds it; every edit triggers [`GradientChange`] on the root. Show a
//! gradient that changed elsewhere with [`GradientEditor::sync`] every frame. The stop and
//! position math is the plain functions at the top of the file.

use bevy::feathers::controls::NumberInputValue;
use bevy::feathers::tokens;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerPress,
};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui::{ComputedNode, InteractionDisabled};
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use bevy::ui_widgets::{Activate, ValueChange};
use bevy::window::SystemCursorIcon;
use prism_bevy_compat::material::{AsBindGroup, ShaderType};
use prism_particles::ParticleGradient;
use prism_particles::curve::{GradientLut, LUT_SAMPLES};

use super::color_picker::{ColorChange, ColorPicker, linear_to_color, spawn_color_picker};
use super::controls::{button, number};
use super::curve_editor::SNAP_T;
use super::editing::{
    EditorClipboard, History, Shortcut, command_down, hover_tint, shift_down, shortcut,
};
use super::style::{InspectorFonts, TextStyle, bg, border, column, row, text};
use crate::theme::{default_color, token};

/// Height of the strip (px).
pub const STRIP_HEIGHT: f32 = 26.0;
/// Frames the widget ignores [`GradientEditor::sync`] after a UI edit.
const HOLD_FRAMES: u8 = 6;
/// Size of a stop handle (px).
const HANDLE_W: f32 = 14.0;
const HANDLE_H: f32 = 20.0;

// ---------------------------------------------------------------------------------------------
// Math (pure)
// ---------------------------------------------------------------------------------------------

/// The stops of `gradient`, to edit.
pub fn stops_of(gradient: &ParticleGradient) -> Vec<(f32, LinearRgba)> {
    gradient.key_list().to_vec()
}

/// A gradient from edited stops (`ParticleGradient::keys` sorts).
pub fn gradient_of(stops: &[(f32, LinearRgba)]) -> ParticleGradient {
    ParticleGradient::keys(stops.iter().copied())
}

/// Inserts a stop at `t` (clamped to `[0, 1]`), after any stop with the same `t`, and returns its
/// index. Stops may share a `t` (a hard edge).
pub fn insert_stop(stops: &mut Vec<(f32, LinearRgba)>, t: f32, color: LinearRgba) -> usize {
    let t = t.clamp(0.0, 1.0);
    let at = stops.partition_point(|s| s.0 <= t);
    stops.insert(at, (t, color));
    at
}

/// Removes stop `i`. The last stop is never removed (a gradient has at least one): returns whether a
/// stop was removed.
pub fn remove_stop(stops: &mut Vec<(f32, LinearRgba)>, i: usize) -> bool {
    if stops.len() <= 1 || i >= stops.len() {
        return false;
    }
    stops.remove(i);
    true
}

/// Moves stop `i` to `t` (clamped to `[0, 1]`). Passing another stop **reorders** them, so the
/// stops stay sorted; returns the stop's new index.
pub fn move_stop(stops: &mut Vec<(f32, LinearRgba)>, i: usize, t: f32) -> usize {
    if i >= stops.len() {
        return i;
    }
    let (_, color) = stops.remove(i);
    insert_stop(stops, t, color)
}

/// The gradient mirrored: every `t` becomes `1 - t` and the order flips.
pub fn reverse_stops(stops: &mut [(f32, LinearRgba)]) {
    stops.reverse();
    for s in stops.iter_mut() {
        s.0 = 1.0 - s.0;
    }
}

/// The table the strip draws: [`ParticleGradient::bake`], what the simulation samples.
pub fn strip_samples(gradient: &ParticleGradient) -> GradientLut {
    gradient.bake()
}

/// The largest color channel of any stop whose alpha is visible (what the strip would clip).
pub fn peak(gradient: &ParticleGradient) -> f32 {
    gradient
        .key_list()
        .iter()
        .filter(|(_, c)| c.alpha > 0.0)
        .map(|(_, c)| c.red.max(c.green).max(c.blue))
        .fold(0.0, f32::max)
}

/// Whether the stop's color is brighter than the strip can show at `exposure_ev`.
pub fn is_clipped(color: LinearRgba, exposure_ev: f32) -> bool {
    color.alpha > 0.0 && color.red.max(color.green).max(color.blue) * 2f32.powf(exposure_ev) > 1.0
}

/// The exposure (EV) at which `gradient`'s brightest value is just white; 0 for a gradient that
/// is not above 1.
pub fn fit_exposure(gradient: &ParticleGradient) -> f32 {
    let p = peak(gradient);
    if p > 1.0 { -p.log2() } else { 0.0 }
}

fn srgb(r: f32, g: f32, b: f32, a: f32) -> LinearRgba {
    let l: LinearRgba = Srgba::new(r, g, b, 1.0).into();
    LinearRgba::new(l.red, l.green, l.blue, a)
}

/// The ready-made gradients of the preset buttons (colors written in sRGB, stored linear).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientPreset {
    /// Hot white-yellow, orange, red, then dark smoke fading out.
    Fire,
    /// Soft gray puff: fades in, then out.
    Smoke,
    /// Opaque white to fully transparent.
    WhiteToClear,
    /// Hue around the wheel.
    Rainbow,
}

impl GradientPreset {
    /// All of them, in button order.
    pub const ALL: [Self; 4] = [Self::Fire, Self::Smoke, Self::WhiteToClear, Self::Rainbow];

    /// Button label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fire => "Fire",
            Self::Smoke => "Smoke",
            Self::WhiteToClear => "White to clear",
            Self::Rainbow => "Rainbow",
        }
    }

    /// The gradient.
    pub fn gradient(self) -> ParticleGradient {
        match self {
            Self::Fire => ParticleGradient::keys([
                (0.0, srgb(1.0, 0.95, 0.65, 0.0)),
                (0.08, srgb(1.0, 0.9, 0.45, 1.0)),
                (0.3, srgb(1.0, 0.5, 0.1, 1.0)),
                (0.65, srgb(0.7, 0.12, 0.05, 0.75)),
                (1.0, srgb(0.12, 0.1, 0.1, 0.0)),
            ]),
            Self::Smoke => ParticleGradient::keys([
                (0.0, srgb(0.3, 0.3, 0.32, 0.0)),
                (0.15, srgb(0.4, 0.4, 0.42, 0.6)),
                (1.0, srgb(0.65, 0.65, 0.68, 0.0)),
            ]),
            Self::WhiteToClear => {
                ParticleGradient::linear(srgb(1.0, 1.0, 1.0, 1.0), srgb(1.0, 1.0, 1.0, 0.0))
            }
            Self::Rainbow => ParticleGradient::keys((0..=6).map(|i| {
                let t = i as f32 / 6.0;
                let c: LinearRgba = Hsla::new(t * 300.0, 1.0, 0.5, 1.0).into();
                (t, c)
            })),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The strip material
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, ShaderType)]
struct StripUniform {
    params: Vec4,
    samples: [Vec4; LUT_SAMPLES],
}

/// The strip's `UiMaterial`: the baked table over a checkerboard.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct GradientStripMaterial {
    #[uniform(0)]
    uniform: StripUniform,
}

impl UiMaterial for GradientStripMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/gradient_strip.wesl".into()
    }
}

/// What a strip node draws (node component; changing it updates the material).
#[derive(Component, Clone, Debug, PartialEq)]
pub struct GradientStrip {
    /// The baked table.
    pub samples: Vec<Vec4>,
    /// The preview marker's `t`.
    pub preview: Option<f32>,
    /// The exposure in stops (EV): the strip draws the table times 2^EV.
    pub exposure: f32,
}

impl GradientStrip {
    fn uniform(&self) -> StripUniform {
        let mut samples = [Vec4::ZERO; LUT_SAMPLES];
        for (o, s) in samples.iter_mut().zip(&self.samples) {
            *o = *s;
        }
        StripUniform {
            params: Vec4::new(
                6.0,
                self.preview.map_or(-1.0, |t| t.clamp(0.0, 1.0)),
                2f32.powf(self.exposure),
                1.0,
            ),
            samples,
        }
    }
}

pub(crate) fn sync_strips(
    mut commands: Commands,
    strips: Query<
        (
            Entity,
            &GradientStrip,
            Option<&MaterialNode<GradientStripMaterial>>,
        ),
        Changed<GradientStrip>,
    >,
    mut materials: ResMut<Assets<GradientStripMaterial>>,
) {
    for (e, s, node) in &strips {
        let uniform = s.uniform();
        if let Some(n) = node
            && let Some(mut m) = materials.get_mut(&n.0)
        {
            m.uniform = uniform;
            continue;
        }
        let h = materials.add(GradientStripMaterial { uniform });
        commands.entity(e).insert(MaterialNode(h));
    }
}

// ---------------------------------------------------------------------------------------------
// The widget
// ---------------------------------------------------------------------------------------------

/// The editor's state (on the root).
#[derive(Component, Clone, Debug)]
pub struct GradientEditor {
    /// The gradient.
    pub gradient: ParticleGradient,
    /// The selected stop.
    pub selected: usize,
    /// A marker moving along `t` (the life fraction now).
    pub preview: Option<f32>,
    /// The editor is unfolded.
    pub open: bool,
    /// The strip's exposure in stops (EV; display only, see the [module](self)).
    pub exposure: f32,
    history: History<ParticleGradient>,
    drag: Option<Drag>,
    hold: u8,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    /// The stop being dragged (its index changes when it passes another).
    index: usize,
    start_t: f32,
}

impl GradientEditor {
    /// A folded editor on `gradient`.
    pub fn new(gradient: ParticleGradient) -> Self {
        Self {
            gradient,
            selected: 0,
            preview: None,
            open: false,
            exposure: 0.0,
            history: History::default(),
            drag: None,
            hold: 0,
        }
    }

    /// The undo and redo steps (see [`editing`](super::editing)).
    pub fn history(&self) -> &History<ParticleGradient> {
        &self.history
    }

    /// A drag is in progress.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether [`sync`](Self::sync) would change anything (or still counts down its hold-off): check
    /// it before taking the component mutably, so an idle editor is not flagged as changed.
    pub fn is_stale(&self, gradient: &ParticleGradient) -> bool {
        self.hold > 0 || (self.drag.is_none() && self.gradient != *gradient)
    }

    /// Shows `gradient` (what the model holds) unless the user edited the widget a moment ago or
    /// is dragging. Call it every frame.
    pub fn sync(&mut self, gradient: &ParticleGradient) {
        if self.hold > 0 {
            self.hold -= 1;
            return;
        }
        if self.drag.is_none() && self.gradient != *gradient {
            self.gradient = gradient.clone();
            self.selected = self.selected.min(self.gradient.key_list().len() - 1);
        }
    }

    fn stops(&self) -> Vec<(f32, LinearRgba)> {
        stops_of(&self.gradient)
    }

    fn selected_stop(&self) -> (f32, LinearRgba) {
        let s = self.gradient.key_list();
        s[self.selected.min(s.len() - 1)]
    }
}

/// The entities of the widget.
#[derive(Component, Clone, Debug)]
pub struct GradientEditorIds {
    /// The root (it has [`GradientEditor`]); [`GradientChange`] is triggered on it.
    pub root: Entity,
    /// The strip node.
    pub strip: Entity,
    /// The row of stop handles under the strip.
    pub stops: Entity,
    /// The unfolded part.
    pub body: Entity,
    /// The selected stop's position field.
    pub position: Entity,
    /// "Delete stop".
    pub delete: Entity,
    /// "Reverse".
    pub reverse: Entity,
    /// The color picker's root (it has [`ColorPicker`]).
    pub picker: Entity,
    /// "Undo".
    pub undo: Entity,
    /// "Redo".
    pub redo: Entity,
    /// "Copy".
    pub copy: Entity,
    /// "Paste".
    pub paste: Entity,
    /// The exposure field (EV).
    pub exposure: Entity,
    /// "Fit" the exposure to the peak.
    pub fit: Entity,
    summary: Entity,
    stop_label: Entity,
    hdr_label: Entity,
}

#[derive(Component, Default, Debug)]
pub(crate) struct GradientView {
    handles: Vec<Entity>,
    shown_position: Option<f32>,
    shown_exposure: Option<f32>,
}

/// Triggered on the root when the user edits the gradient.
#[derive(EntityEvent, Clone, Debug)]
pub struct GradientChange {
    /// The root.
    pub entity: Entity,
    /// The new gradient.
    pub gradient: ParticleGradient,
    /// The interaction ended (a drag released; every other edit is final).
    pub is_final: bool,
    /// The editor's own undo or redo (`Cmd+Z` over it) brought this value back: a host that
    /// keeps an undo stack of its own must not record it as an edit.
    pub restored: bool,
}

/// A stop handle under the strip.
#[derive(Component, Clone, Copy, Debug)]
pub struct StopHandle {
    /// The editor root.
    pub editor: Entity,
    /// The stop it shows.
    pub index: usize,
}

#[derive(Component, Clone, Copy, Debug)]
struct Action {
    editor: Entity,
    kind: ActionKind,
}

#[derive(Clone, Copy, Debug)]
enum ActionKind {
    Preset(GradientPreset),
    Delete,
    Reverse,
    Undo,
    Redo,
    Copy,
    Paste,
    FitExposure,
}

#[derive(Component, Clone, Copy, Debug)]
struct ExposureField(Entity);

#[derive(Component, Clone, Copy, Debug)]
struct PositionField(Entity);

#[derive(Component, Clone, Copy, Debug)]
struct SummaryOf(Entity);

/// Spawns the editor on `gradient` (folded) as a child of `parent`.
pub fn spawn_gradient_editor(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    gradient: ParticleGradient,
) -> GradientEditorIds {
    let initial = gradient.key_list()[0].1;
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..column(4.0)
            },
            ChildOf(parent),
            Name::new("prism_inspector: gradient editor"),
        ))
        .id();
    let strip = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(STRIP_HEIGHT),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            border(tokens::SLIDER_BAR),
            TabIndex(0),
            EntityCursor::System(SystemCursorIcon::Crosshair),
            ChildOf(root),
            Name::new("prism_inspector: gradient strip"),
        ))
        .observe(on_strip_press)
        .observe(on_strip_click)
        .observe(on_strip_key)
        .id();
    let stops = commands
        .spawn((
            Node {
                display: Display::None,
                width: Val::Percent(100.0),
                height: Val::Px(HANDLE_H + 2.0),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let summary = commands
        .spawn((
            text(fonts, "", TextStyle::MonoDim),
            ChildOf(root),
            SummaryOf(root),
        ))
        .observe(on_summary_click)
        .id();

    let body = commands
        .spawn((
            Node {
                display: Display::None,
                ..column(4.0)
            },
            bg(tokens::SUBPANE_BODY_BG),
            ChildOf(root),
        ))
        .id();
    let presets = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(3.0),
                ..row(4.0)
            },
            ChildOf(body),
        ))
        .id();
    for p in GradientPreset::ALL {
        button(commands, presets, p.label(), false)
            .insert(Action {
                editor: root,
                kind: ActionKind::Preset(p),
            })
            .observe(on_action);
    }
    let reverse = button(commands, presets, "Reverse", false)
        .insert(Action {
            editor: root,
            kind: ActionKind::Reverse,
        })
        .observe(on_action)
        .id();
    let stoprow = commands.spawn((row(6.0), ChildOf(body))).id();
    let stop_label = commands
        .spawn((text(fonts, "stop", TextStyle::Dim), ChildOf(stoprow)))
        .id();
    commands.spawn((
        text(fonts, "position", TextStyle::MonoDim),
        ChildOf(stoprow),
    ));
    let position = number(commands, stoprow, 0.0)
        .insert(PositionField(root))
        .observe(on_position)
        .id();
    let delete = button(commands, stoprow, "Delete stop", false)
        .insert(Action {
            editor: root,
            kind: ActionKind::Delete,
        })
        .observe(on_action)
        .id();
    let picker = spawn_color_picker(commands, fonts, body, initial).root;
    commands.entity(picker).observe(on_color);
    let histrow = commands.spawn((row(4.0), ChildOf(body))).id();
    let mut hist = [Entity::PLACEHOLDER; 4];
    for (i, (label, kind)) in [
        ("Undo", ActionKind::Undo),
        ("Redo", ActionKind::Redo),
        ("Copy", ActionKind::Copy),
        ("Paste", ActionKind::Paste),
    ]
    .into_iter()
    .enumerate()
    {
        hist[i] = button(commands, histrow, label, false)
            .insert(Action { editor: root, kind })
            .observe(on_action)
            .id();
    }
    let exprow = commands.spawn((row(6.0), ChildOf(body))).id();
    commands.spawn((
        text(fonts, "strip exposure (EV)", TextStyle::MonoDim),
        ChildOf(exprow),
    ));
    let exposure = number(commands, exprow, 0.0)
        .insert(ExposureField(root))
        .observe(on_exposure)
        .id();
    let fit = button(commands, exprow, "Fit", false)
        .insert(Action {
            editor: root,
            kind: ActionKind::FitExposure,
        })
        .observe(on_action)
        .id();
    let hdr_label = commands
        .spawn((text(fonts, "", TextStyle::MonoDim), ChildOf(exprow)))
        .id();
    commands.spawn((
        text(
            fonts,
            "click adds · Del removes · Shift snaps · arrows nudge · [ ] select",
            TextStyle::MonoDim,
        ),
        ChildOf(body),
    ));

    let ids = GradientEditorIds {
        root,
        strip,
        stops,
        body,
        position,
        delete,
        reverse,
        picker,
        undo: hist[0],
        redo: hist[1],
        copy: hist[2],
        paste: hist[3],
        exposure,
        fit,
        summary,
        stop_label,
        hdr_label,
    };
    commands.entity(root).insert((
        GradientEditor::new(gradient),
        ids.clone(),
        GradientView::default(),
    ));
    ids
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

/// Records an edit: remembers the old gradient for undo, shows `gradient`, holds off `sync` and
/// announces it.
fn commit(
    commands: &mut Commands,
    root: Entity,
    editor: &mut GradientEditor,
    gradient: ParticleGradient,
    is_final: bool,
) {
    editor.history.record(&editor.gradient, &gradient, is_final);
    show(commands, root, editor, gradient, is_final, false);
}

/// Shows `gradient` and announces it, without touching the history.
fn show(
    commands: &mut Commands,
    root: Entity,
    editor: &mut GradientEditor,
    gradient: ParticleGradient,
    is_final: bool,
    restored: bool,
) {
    editor.gradient = gradient.clone();
    editor.hold = HOLD_FRAMES;
    editor.selected = editor.selected.min(editor.gradient.key_list().len() - 1);
    commands.trigger(GradientChange {
        entity: root,
        gradient,
        is_final,
        restored,
    });
}

/// Undo, redo, copy or paste on `editor`.
fn run_shortcut(
    what: Shortcut,
    commands: &mut Commands,
    root: Entity,
    editor: &mut GradientEditor,
    clipboard: &mut Option<ResMut<EditorClipboard>>,
) {
    match what {
        Shortcut::Undo => {
            if let Some(prev) = editor.history.undo(&editor.gradient) {
                show(commands, root, editor, prev, true, true);
            }
        }
        Shortcut::Redo => {
            if let Some(next) = editor.history.redo(&editor.gradient) {
                show(commands, root, editor, next, true, true);
            }
        }
        Shortcut::Copy => {
            if let Some(c) = clipboard {
                c.gradient = Some(editor.gradient.clone());
            }
        }
        Shortcut::Paste => {
            if let Some(g) = clipboard.as_ref().and_then(|c| c.gradient.clone()) {
                editor.selected = 0;
                commit(commands, root, editor, g, true);
            }
        }
    }
}

fn strip_width(nodes: &Query<&ComputedNode>, strip: Entity) -> f32 {
    nodes
        .get(strip)
        .map(|n| n.size().x * n.inverse_scale_factor())
        .ok()
        .filter(|w| *w > 1.0)
        .unwrap_or(400.0)
}

fn strip_owner(ids: &Query<&GradientEditorIds>, strip: Entity) -> Option<Entity> {
    ids.iter().find(|i| i.strip == strip).map(|i| i.root)
}

fn on_strip_press(
    mut ev: On<PointerPress>,
    ids: Query<&GradientEditorIds>,
    mut focus: ResMut<InputFocus>,
) {
    if ev.button == PointerButton::Primary && strip_owner(&ids, ev.entity).is_some() {
        ev.propagate(false);
        focus.set(ev.entity, FocusCause::Pressed);
    }
}

/// A click on the strip: unfolds a folded editor; on an unfolded one, adds a stop with the color
/// the gradient has there.
fn on_strip_click(
    mut ev: On<PointerClick>,
    ids: Query<&GradientEditorIds>,
    mut editors: Query<&mut GradientEditor>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary || ev.original_event_target() != ev.entity {
        return;
    }
    let Some(root) = strip_owner(&ids, ev.entity) else {
        return;
    };
    ev.propagate(false);
    let Ok(mut editor) = editors.get_mut(root) else {
        return;
    };
    if !editor.open {
        editor.open = true;
        return;
    }
    let Some(pos) = ev.hit.position else { return };
    let t = (pos.x + 0.5).clamp(0.0, 1.0);
    let color = editor.gradient.sample(t);
    let mut stops = editor.stops();
    editor.selected = insert_stop(&mut stops, t, color);
    let g = gradient_of(&stops);
    commit(&mut commands, root, &mut editor, g, true);
}

fn on_summary_click(
    mut ev: On<PointerClick>,
    summaries: Query<&SummaryOf>,
    mut editors: Query<&mut GradientEditor>,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    ev.propagate(false);
    if let Ok(SummaryOf(root)) = summaries.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(*root)
    {
        e.open = !e.open;
    }
}

/// Keys of the strip: Delete, left/right, `[` and `]`, and the undo, copy and paste shortcuts.
fn on_strip_key(
    ev: On<FocusedInput<KeyboardInput>>,
    ids: Query<&GradientEditorIds>,
    mut editors: Query<&mut GradientEditor>,
    keys_down: Option<Res<ButtonInput<KeyCode>>>,
    mut clipboard: Option<ResMut<EditorClipboard>>,
    mut commands: Commands,
) {
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    let Some(root) = strip_owner(&ids, ev.event_target()) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(root) else {
        return;
    };
    let code = ev.input.key_code;
    let (command, shift) = (command_down(&keys_down), shift_down(&keys_down));
    if let Some(what) = shortcut(code, command, shift) {
        run_shortcut(what, &mut commands, root, &mut editor, &mut clipboard);
        return;
    }
    let n = editor.gradient.key_list().len();
    let i = editor.selected.min(n - 1);
    match code {
        KeyCode::Delete | KeyCode::Backspace => remove_selected(&mut commands, root, &mut editor),
        KeyCode::BracketLeft => editor.selected = i.saturating_sub(1),
        KeyCode::BracketRight => editor.selected = (i + 1).min(n - 1),
        KeyCode::ArrowLeft | KeyCode::ArrowRight => {
            let step = if shift { SNAP_T } else { SNAP_T / 10.0 };
            let (t, _) = editor.gradient.key_list()[i];
            let t = if code == KeyCode::ArrowLeft {
                t - step
            } else {
                t + step
            };
            let mut stops = editor.stops();
            editor.selected = move_stop(&mut stops, i, t);
            commit(&mut commands, root, &mut editor, gradient_of(&stops), true);
        }
        _ => {}
    }
}

fn remove_selected(commands: &mut Commands, root: Entity, editor: &mut GradientEditor) {
    let mut stops = editor.stops();
    if remove_stop(&mut stops, editor.selected) {
        editor.selected = editor.selected.min(stops.len() - 1);
        commit(commands, root, editor, gradient_of(&stops), true);
    }
}

fn on_handle_press(
    mut ev: On<PointerPress>,
    handles: Query<&StopHandle>,
    ids: Query<&GradientEditorIds>,
    mut editors: Query<&mut GradientEditor>,
    mut focus: ResMut<InputFocus>,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    if let Ok(mut e) = editors.get_mut(h.editor) {
        e.selected = h.index.min(e.gradient.key_list().len() - 1);
    }
    if let Ok(i) = ids.get(h.editor) {
        focus.set(i.strip, FocusCause::Pressed);
    }
}

fn on_handle_click(
    mut ev: On<PointerClick>,
    handles: Query<&StopHandle>,
    mut editors: Query<&mut GradientEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Secondary {
        return;
    }
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
    {
        e.selected = h.index.min(e.gradient.key_list().len() - 1);
        remove_selected(&mut commands, h.editor, &mut e);
    }
}

fn on_handle_drag_start(
    mut ev: On<PointerDragStart>,
    handles: Query<&StopHandle>,
    mut editors: Query<&mut GradientEditor>,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
        && let Some(&(t, _)) = e.gradient.key_list().get(h.index)
    {
        e.selected = h.index;
        e.drag = Some(Drag {
            index: h.index,
            start_t: t,
        });
    }
}

fn on_handle_drag(
    mut ev: On<PointerDrag>,
    handles: Query<&StopHandle>,
    ids: Query<&GradientEditorIds>,
    nodes: Query<&ComputedNode>,
    keys_down: Option<Res<ButtonInput<KeyCode>>>,
    mut editors: Query<&mut GradientEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    let (Ok(mut editor), Ok(i)) = (editors.get_mut(h.editor), ids.get(h.editor)) else {
        return;
    };
    let Some(drag) = editor.drag else { return };
    let mut t = drag.start_t + ev.distance.x / strip_width(&nodes, i.strip);
    if shift_down(&keys_down) {
        t = super::curve_editor::snap(t, SNAP_T);
    }
    let mut stops = editor.stops();
    let new = move_stop(&mut stops, drag.index, t);
    editor.drag = Some(Drag { index: new, ..drag });
    editor.selected = new;
    commit(
        &mut commands,
        h.editor,
        &mut editor,
        gradient_of(&stops),
        false,
    );
}

fn on_handle_drag_end(
    mut ev: On<PointerDragEnd>,
    handles: Query<&StopHandle>,
    mut editors: Query<&mut GradientEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
        && e.drag.take().is_some()
    {
        let g = e.gradient.clone();
        commit(&mut commands, h.editor, &mut e, g, true);
    }
}

fn on_action(
    ev: On<Activate>,
    actions: Query<&Action>,
    mut editors: Query<&mut GradientEditor>,
    mut clipboard: Option<ResMut<EditorClipboard>>,
    mut commands: Commands,
) {
    let Ok(a) = actions.get(ev.entity) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(a.editor) else {
        return;
    };
    match a.kind {
        ActionKind::Preset(p) => {
            editor.selected = 0;
            commit(&mut commands, a.editor, &mut editor, p.gradient(), true);
        }
        ActionKind::Delete => remove_selected(&mut commands, a.editor, &mut editor),
        ActionKind::Undo => run_shortcut(
            Shortcut::Undo,
            &mut commands,
            a.editor,
            &mut editor,
            &mut clipboard,
        ),
        ActionKind::Redo => run_shortcut(
            Shortcut::Redo,
            &mut commands,
            a.editor,
            &mut editor,
            &mut clipboard,
        ),
        ActionKind::Copy => run_shortcut(
            Shortcut::Copy,
            &mut commands,
            a.editor,
            &mut editor,
            &mut clipboard,
        ),
        ActionKind::Paste => run_shortcut(
            Shortcut::Paste,
            &mut commands,
            a.editor,
            &mut editor,
            &mut clipboard,
        ),
        // Rounded down, so the rounded value still fits the peak.
        ActionKind::FitExposure => {
            editor.exposure = (fit_exposure(&editor.gradient) * 100.0).floor() / 100.0;
        }
        ActionKind::Reverse => {
            let mut stops = editor.stops();
            reverse_stops(&mut stops);
            editor.selected = stops.len() - 1 - editor.selected.min(stops.len() - 1);
            commit(
                &mut commands,
                a.editor,
                &mut editor,
                gradient_of(&stops),
                true,
            );
        }
    }
}

fn on_position(
    ev: On<bevy::ui_widgets::ValueChange<f32>>,
    fields: Query<&PositionField>,
    mut editors: Query<&mut GradientEditor>,
    mut commands: Commands,
) {
    let Ok(PositionField(root)) = fields.get(ev.source) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(*root) else {
        return;
    };
    if !ev.value.is_finite() {
        return;
    }
    let mut stops = editor.stops();
    let i = editor.selected.min(stops.len() - 1);
    editor.selected = move_stop(&mut stops, i, ev.value);
    commit(
        &mut commands,
        *root,
        &mut editor,
        gradient_of(&stops),
        ev.is_final,
    );
}

fn on_exposure(
    ev: On<ValueChange<f32>>,
    fields: Query<&ExposureField>,
    mut editors: Query<&mut GradientEditor>,
) {
    let Ok(ExposureField(root)) = fields.get(ev.source) else {
        return;
    };
    if let Ok(mut editor) = editors.get_mut(*root)
        && ev.value.is_finite()
    {
        editor.exposure = ev.value.clamp(-12.0, 12.0);
    }
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// The color picker changed: recolors the selected stop (linear).
fn on_color(
    ev: On<ColorChange>,
    ids: Query<(&GradientEditorIds, &mut GradientEditor)>,
    mut commands: Commands,
) {
    let mut ids = ids;
    for (i, mut editor) in &mut ids {
        if i.picker != ev.entity {
            continue;
        }
        let mut stops = editor.stops();
        let sel = editor.selected.min(stops.len() - 1);
        if stops[sel].1 == ev.value {
            return;
        }
        stops[sel].1 = ev.value;
        commit(
            &mut commands,
            i.root,
            &mut editor,
            gradient_of(&stops),
            ev.is_final,
        );
        return;
    }
}

// ---------------------------------------------------------------------------------------------
// Showing the state
// ---------------------------------------------------------------------------------------------

fn summary_text(gradient: &ParticleGradient, open: bool) -> String {
    let n = gradient.key_list().len();
    let hint = if open {
        "click here to fold"
    } else {
        "click the strip to edit"
    };
    let p = peak(gradient);
    let hdr = if p > 1.0 {
        format!(" · HDR peak {}", (p * 100.0).round() / 100.0)
    } else {
        String::new()
    };
    format!("{n} stop{}{hdr} · {hint}", if n == 1 { "" } else { "s" })
}

/// A stop handle's border: white when selected, orange when the strip clips it, and white under
/// the pointer.
fn stop_edge(selected: bool, clipped: bool, hovered: bool) -> Color {
    if hovered || (selected && !clipped) {
        Color::WHITE
    } else if clipped {
        default_color(&token::HDR_EDGE)
    } else {
        default_color(&token::HANDLE_EDGE)
    }
}

/// Repaints the stop handles whose hover state changed.
pub(crate) fn hover_handles(
    handles: Query<(&StopHandle, &Hovered, &BackgroundColor, &mut BorderColor), Changed<Hovered>>,
    editors: Query<&GradientEditor>,
) {
    for (h, hov, _, mut bc) in handles {
        let Ok(e) = editors.get(h.editor) else {
            continue;
        };
        let stops = e.gradient.key_list();
        let Some((_, c)) = stops.get(h.index) else {
            continue;
        };
        let selected = e.selected == h.index;
        *bc = BorderColor::all(stop_edge(selected, is_clipped(*c, 0.0), hov.get()));
    }
}

/// Gives the strip the focus ring while it holds the keyboard.
pub(crate) fn focus_rings(
    mut commands: Commands,
    focus: Res<InputFocus>,
    ids: Query<&GradientEditorIds>,
    mut rings: Local<Vec<Entity>>,
) {
    if !focus.is_changed() {
        return;
    }
    let now = focus.get();
    for i in &ids {
        let on = now == Some(i.strip);
        let was = rings.contains(&i.strip);
        if on && !was {
            commands.entity(i.strip).insert(border(tokens::FOCUS_RING));
            rings.push(i.strip);
        } else if !on && was {
            commands.entity(i.strip).insert(border(tokens::SLIDER_BAR));
            rings.retain(|e| *e != i.strip);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_editors(
    mut commands: Commands,
    focus: Res<InputFocus>,
    mut editors: Query<
        (&GradientEditor, &GradientEditorIds, &mut GradientView),
        Changed<GradientEditor>,
    >,
    mut nodes: Query<&mut Node>,
    hovers: Query<&Hovered>,
    mut texts: Query<&mut Text>,
    mut pickers: Query<&mut ColorPicker>,
) {
    for (editor, ids, mut view) in &mut editors {
        let stops = editor.stops();
        commands.entity(ids.strip).insert(GradientStrip {
            samples: strip_samples(&editor.gradient).to_vec(),
            preview: editor.preview,
            exposure: editor.exposure,
        });
        let display = if editor.open {
            Display::Flex
        } else {
            Display::None
        };
        for e in [ids.body, ids.stops] {
            if let Ok(mut n) = nodes.get_mut(e)
                && n.display != display
            {
                n.display = display;
            }
        }
        if let Ok(mut t) = texts.get_mut(ids.summary) {
            let s = summary_text(&editor.gradient, editor.open);
            if t.0 != s {
                t.0 = s;
            }
        }
        if !editor.open {
            continue;
        }

        // Handles: one per stop, kept by index (a drag's entity stays the same).
        while view.handles.len() > stops.len() {
            if let Some(h) = view.handles.pop() {
                commands.entity(h).despawn();
            }
        }
        while view.handles.len() < stops.len() {
            let index = view.handles.len();
            let h = commands
                .spawn((
                    StopHandle {
                        editor: ids.root,
                        index,
                    },
                    Hovered::default(),
                    EntityCursor::System(SystemCursorIcon::Grab),
                    ChildOf(ids.stops),
                ))
                .observe(on_handle_press)
                .observe(on_handle_click)
                .observe(on_handle_drag_start)
                .observe(on_handle_drag)
                .observe(on_handle_drag_end)
                .id();
            view.handles.push(h);
        }
        for (i, (t, c)) in stops.iter().enumerate() {
            let selected = i == editor.selected;
            let hovered = hovers.get(view.handles[i]).is_ok_and(Hovered::get);
            let clipped = is_clipped(*c, 0.0);
            let mut opaque = *c;
            opaque.alpha = 1.0;
            commands.entity(view.handles[i]).insert((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(t * 100.0),
                    top: Val::Px(if selected { 0.0 } else { 2.0 }),
                    width: Val::Px(HANDLE_W),
                    height: Val::Px(if selected { HANDLE_H } else { HANDLE_H - 2.0 }),
                    margin: UiRect::left(Val::Px(-HANDLE_W / 2.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..default()
                },
                BackgroundColor(hover_tint(linear_to_color(opaque), hovered)),
                BorderColor::all(stop_edge(selected, clipped, hovered)),
                StopHandle {
                    editor: ids.root,
                    index: i,
                },
            ));
        }

        let i = editor.selected.min(stops.len() - 1);
        if let Ok(mut t) = texts.get_mut(ids.stop_label) {
            let s = format!("stop {}/{}", i + 1, stops.len());
            if t.0 != s {
                t.0 = s;
            }
        }
        let (t, color) = editor.selected_stop();
        if view.shown_position != Some(t) {
            view.shown_position = Some(t);
            if focus.get() != Some(ids.position) {
                commands
                    .entity(ids.position)
                    .insert(NumberInputValue::F32((t * 1e4).round() / 1e4));
            }
        }
        if let Ok(mut p) = pickers.get_mut(ids.picker) {
            p.set(&mut commands, ids.picker, color);
        }
        if stops.len() <= 1 {
            commands.entity(ids.delete).insert(InteractionDisabled);
        } else {
            commands.entity(ids.delete).remove::<InteractionDisabled>();
        }
        for (b, on) in [
            (ids.undo, editor.history.can_undo()),
            (ids.redo, editor.history.can_redo()),
        ] {
            if on {
                commands.entity(b).remove::<InteractionDisabled>();
            } else {
                commands.entity(b).insert(InteractionDisabled);
            }
        }
        // HDR: the exposure and what the strip clips.
        let p = peak(&editor.gradient);
        if let Ok(mut t) = texts.get_mut(ids.hdr_label) {
            let s = if p > 1.0 {
                let clipped = stops
                    .iter()
                    .filter(|(_, c)| is_clipped(*c, editor.exposure))
                    .count();
                if clipped == 0 {
                    format!("peak {} fits", round2(p))
                } else {
                    format!(
                        "peak {}: {clipped} stop{} clipped (orange)",
                        round2(p),
                        if clipped == 1 { "" } else { "s" }
                    )
                }
            } else {
                String::new()
            };
            if t.0 != s {
                t.0 = s;
            }
        }
        if p > 1.0 {
            commands.entity(ids.fit).remove::<InteractionDisabled>();
        } else {
            commands.entity(ids.fit).insert(InteractionDisabled);
        }
        if view.shown_exposure != Some(editor.exposure) {
            view.shown_exposure = Some(editor.exposure);
            if focus.get() != Some(ids.exposure) {
                commands
                    .entity(ids.exposure)
                    .insert(NumberInputValue::F32(round2(editor.exposure)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: LinearRgba = LinearRgba::new(1.0, 0.0, 0.0, 1.0);
    const GREEN: LinearRgba = LinearRgba::new(0.0, 1.0, 0.0, 1.0);
    const BLUE: LinearRgba = LinearRgba::new(0.0, 0.0, 1.0, 1.0);

    fn ts(s: &[(f32, LinearRgba)]) -> Vec<f32> {
        s.iter().map(|s| s.0).collect()
    }

    #[test]
    fn inserting_keeps_the_stops_sorted_and_returns_the_index() {
        let mut s = vec![(0.0, RED), (1.0, BLUE)];
        assert_eq!(insert_stop(&mut s, 0.5, GREEN), 1);
        assert_eq!(ts(&s), [0.0, 0.5, 1.0]);
        assert_eq!(s[1].1, GREEN);
        // Clamped to [0, 1].
        assert_eq!(insert_stop(&mut s, 7.0, RED), 3);
        assert_eq!(
            insert_stop(&mut s, -7.0, RED),
            1,
            "after the stop already at 0"
        );
        assert_eq!(ts(&s), [0.0, 0.0, 0.5, 1.0, 1.0]);
        // Equal stops are allowed (a hard edge) and the newcomer goes after the existing one.
        let mut s = vec![(0.0, RED), (0.5, GREEN)];
        assert_eq!(insert_stop(&mut s, 0.5, BLUE), 2);
        assert_eq!(s[1].1, GREEN);
    }

    #[test]
    fn removing_never_empties_the_gradient() {
        let mut s = vec![(0.0, RED), (0.5, GREEN), (1.0, BLUE)];
        assert!(remove_stop(&mut s, 1));
        assert_eq!(ts(&s), [0.0, 1.0]);
        assert!(remove_stop(&mut s, 0));
        assert!(!remove_stop(&mut s, 0), "the last stop stays");
        assert_eq!(s, vec![(1.0, BLUE)]);
        assert!(!remove_stop(&mut s, 3));
        // It still makes a valid gradient.
        assert_eq!(gradient_of(&s).sample(0.2), BLUE);
    }

    #[test]
    fn moving_past_a_neighbour_reorders_the_stops() {
        let mut s = vec![(0.0, RED), (0.5, GREEN), (1.0, BLUE)];
        // Red passes green: green is now first.
        let i = move_stop(&mut s, 0, 0.8);
        assert_eq!(i, 1);
        assert_eq!(
            s.iter().map(|x| x.1).collect::<Vec<_>>(),
            [GREEN, RED, BLUE]
        );
        assert_eq!(ts(&s), [0.5, 0.8, 1.0]);
        // And back, clamped to [0, 1].
        let i = move_stop(&mut s, 1, -3.0);
        assert_eq!(i, 0);
        assert_eq!(s[0], (0.0, RED));
        let i = move_stop(&mut s, 0, 9.0);
        assert_eq!(i, 2);
        assert_eq!(s[2], (1.0, RED));
        assert!(s.windows(2).all(|w| w[0].0 <= w[1].0));
        // An out-of-range index does nothing.
        assert_eq!(move_stop(&mut s, 7, 0.5), 7);
    }

    #[test]
    fn reversing_mirrors_positions_and_order() {
        let mut s = vec![(0.0, RED), (0.25, GREEN), (1.0, BLUE)];
        reverse_stops(&mut s);
        assert_eq!(ts(&s), [0.0, 0.75, 1.0]);
        assert_eq!(
            s.iter().map(|x| x.1).collect::<Vec<_>>(),
            [BLUE, GREEN, RED]
        );
        let g = gradient_of(&s);
        assert_eq!(g.sample(0.0), BLUE);
        assert_eq!(g.sample(1.0), RED);
        // Twice is the identity.
        reverse_stops(&mut s);
        assert_eq!(ts(&s), [0.0, 0.25, 1.0]);
    }

    #[test]
    fn the_strip_is_the_baked_table_and_the_table_is_sample() {
        for p in GradientPreset::ALL {
            let g = p.gradient();
            let lut = strip_samples(&g);
            for (i, v) in lut.iter().enumerate() {
                let t = i as f32 / (LUT_SAMPLES - 1) as f32;
                let c = g.sample(t);
                assert_eq!(
                    *v,
                    Vec4::new(c.red, c.green, c.blue, c.alpha),
                    "{p:?} at {t}"
                );
            }
        }
        let strip = GradientStrip {
            samples: strip_samples(&GradientPreset::Fire.gradient()).to_vec(),
            preview: Some(0.25),
            exposure: -2.0,
        };
        let u = strip.uniform();
        assert_eq!(u.samples[10], strip.samples[10]);
        assert_eq!(u.params.y, 0.25);
        assert_eq!(u.params.z, 0.25, "2^-2");
    }

    #[test]
    fn hdr_stops_are_found_and_the_exposure_brings_them_into_range() {
        let ldr = ParticleGradient::linear(LinearRgba::BLACK, LinearRgba::WHITE);
        assert_eq!(peak(&ldr), 1.0);
        assert_eq!(fit_exposure(&ldr), 0.0, "nothing to fit");
        let hdr = ParticleGradient::keys([
            (0.0, LinearRgba::new(5.0, 2.0, 0.5, 1.0)),
            (0.5, LinearRgba::new(8.0, 8.0, 8.0, 0.0)),
            (1.0, LinearRgba::new(0.2, 0.1, 0.0, 1.0)),
        ]);
        assert_eq!(peak(&hdr), 5.0, "a fully transparent stop is not counted");
        let ev = fit_exposure(&hdr);
        assert!((ev + 5f32.log2()).abs() < 1e-6);
        let c = LinearRgba::new(5.0, 2.0, 0.5, 1.0);
        assert!(is_clipped(c, 0.0));
        assert!(
            !is_clipped(c, ev - 1e-3),
            "at the fitted exposure the peak just fits"
        );
        assert!(!is_clipped(LinearRgba::new(9.0, 0.0, 0.0, 0.0), 0.0));
        assert!(summary_text(&hdr, false).contains("HDR peak 5"));
        assert!(!summary_text(&ldr, false).contains("HDR"));
    }

    #[test]
    fn presets_are_valid_and_in_linear_space() {
        for p in GradientPreset::ALL {
            let g = p.gradient();
            let s = g.key_list();
            assert!(!s.is_empty() && !p.label().is_empty());
            assert!(s.windows(2).all(|w| w[0].0 <= w[1].0), "{p:?} sorted");
            assert!(s.iter().all(|(t, _)| (0.0..=1.0).contains(t)));
        }
        let w = GradientPreset::WhiteToClear.gradient();
        assert_eq!((w.sample(0.0).alpha, w.sample(1.0).alpha), (1.0, 0.0));
        assert!((w.sample(0.0).red - 1.0).abs() < 1e-6);
        // Fire: an sRGB orange is a much darker *linear* green than 0.5.
        let fire = GradientPreset::Fire.gradient();
        let orange = fire.sample(0.3);
        assert!(orange.green < 0.3 && orange.red > 0.99, "{orange:?}");
        let rainbow = GradientPreset::Rainbow.gradient();
        assert_eq!(rainbow.key_list().len(), 7);
        assert!(rainbow.sample(0.0).red > 0.99 && rainbow.sample(0.0).green < 0.01);
    }

    #[test]
    fn the_editor_shows_the_source_unless_it_just_edited() {
        let mut e = GradientEditor::new(ParticleGradient::constant(RED));
        let other = ParticleGradient::linear(GREEN, BLUE);
        e.sync(&other);
        assert_eq!(e.gradient, other);
        e.hold = 1;
        e.sync(&ParticleGradient::constant(RED));
        assert_eq!(e.gradient, other);
        e.sync(&ParticleGradient::constant(RED));
        assert_eq!(e.gradient, ParticleGradient::constant(RED));
        e.selected = 5;
        e.sync(&other);
        assert_eq!(e.selected, 1, "the selection stays in range");
        e.drag = Some(Drag {
            index: 0,
            start_t: 0.0,
        });
        e.sync(&ParticleGradient::constant(BLUE));
        assert_eq!(e.gradient, other, "never while dragging");
    }

    #[test]
    fn the_new_stop_takes_the_color_the_gradient_has_there() {
        let g = ParticleGradient::linear(RED, BLUE);
        let mut s = stops_of(&g);
        let c = g.sample(0.25);
        let i = insert_stop(&mut s, 0.25, c);
        let g2 = gradient_of(&s);
        assert_eq!(i, 1);
        for t in [0.0, 0.1, 0.25, 0.6, 1.0] {
            let (a, b) = (g.sample(t), g2.sample(t));
            assert!(
                (a.red - b.red).abs() < 1e-6 && (a.blue - b.blue).abs() < 1e-6,
                "adding a stop on the gradient does not change it (t = {t})"
            );
        }
    }
}
